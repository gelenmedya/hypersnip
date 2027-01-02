//! The annotations of a snip as a model, pure: the vector items with their ids and z-order, the selection of the snip itself, the
//! current tool and style, hit-testing, the handles and the undo history. Nothing here knows about windows, GPUI or pixels of a
//! picture: the overlay draws what this says, and `raster.rs` draws the same items onto the captured pixels for the file.
//!
//! COORDINATES. Everything is in device pixels of the VIRTUAL SCREEN, as `f32` (the rectangle of the snip is whole pixels, the items
//! may sit between them). So an item that was drawn over a 150 % monitor and one over a 100 % monitor are in the same space, and the
//! export is a plain subtraction of the snip's origin. Widths are device pixels too, fixed when the item is made: [`Doc::unit`] is the
//! scale of the monitor the snip began on, and the three sizes of the tool bar are multiples of it, so a stroke looks the same size on
//! the screen it was drawn on and is exactly that many pixels in the file.

use super::boxed::{BoxChoice, BoxLook, Boxed, CORNERS, OPACITY_MIN};
use super::shapes::{self, Entry, Form};
use super::edit::Editor;
use super::input::Move;
use super::line::{self, Choice, Dash, Head, Label, LabelChoice, LabelLook, Look, Place, Placed, Shape};
use super::markup::{self, Button};
use super::text_layout::{self, Align, Layout, Setting, TextFont};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::rect::Rect;

pub type PtF = (f32, f32);

/// A rectangle in `f32`, normalised (`l <= r`, `t <= b`) by [`FRect::from_pts`].
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FRect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl FRect {
    pub fn from_pts(a: PtF, b: PtF) -> FRect {
        FRect { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0), b: a.1.max(b.1) }
    }
    pub fn of(r: Rect) -> FRect {
        FRect { l: r.left as f32, t: r.top as f32, r: r.right as f32, b: r.bottom as f32 }
    }
    pub fn width(&self) -> f32 {
        self.r - self.l
    }
    pub fn height(&self) -> f32 {
        self.b - self.t
    }
    pub fn contains(&self, p: PtF) -> bool {
        p.0 >= self.l && p.0 <= self.r && p.1 >= self.t && p.1 <= self.b
    }
    pub fn inflate(&self, d: f32) -> FRect {
        FRect { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d }
    }
    pub fn translate(&self, d: PtF) -> FRect {
        FRect { l: self.l + d.0, t: self.t + d.1, r: self.r + d.0, b: self.b + d.1 }
    }
    pub fn intersect(&self, o: &FRect) -> Option<FRect> {
        let r = FRect { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) };
        (r.r > r.l && r.b > r.t).then_some(r)
    }
    pub fn union(&self, o: &FRect) -> FRect {
        FRect { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }
    /// The whole pixels that hold it, cut to `limit`.
    pub fn to_rect(self, limit: &Rect) -> Rect {
        Rect::new(self.l.floor() as i32, self.t.floor() as i32, self.r.ceil() as i32, self.b.ceil() as i32).intersect(limit)
    }
}

/// An opaque colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    /// Black or white, whichever reads on this colour (the digit of a numbered marker).
    pub fn contrast(&self) -> Color {
        let lum = 0.299 * f32::from(self.0) + 0.587 * f32::from(self.1) + 0.114 * f32::from(self.2);
        if lum > 150.0 { Color(0, 0, 0) } else { Color(255, 255, 255) }
    }
}

/// The eight standard swatches (the accent comes before them, from the look, and a picked colour after).
pub const STANDARD: [Color; 8] = [
    Color(0xE5, 0x48, 0x4D), // red
    Color(0xF7, 0x6B, 0x15), // orange
    Color(0xFF, 0xC5, 0x3D), // yellow
    Color(0x30, 0xA4, 0x6C), // green
    Color(0x00, 0x90, 0xFF), // blue
    Color(0x8E, 0x4E, 0xC6), // purple
    Color(0x00, 0x00, 0x00), // black
    Color(0xFF, 0xFF, 0xFF), // white
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    /// A rectangle of the picture to cut, copy or move.
    Area,
    Arrow,
    Line,
    Rect,
    Ellipse,
    /// The shapes and call-outs of the picker.
    Shape,
    Text,
    Pencil,
    Marker,
    Number,
    Censor,
    Lens,
    Eraser,
    /// A background in a new colour, what stands on it left in place.
    Fill,
    Spotlight,
    Crop,
    Picker,
}

impl Tool {
    /// The bar's order.
    pub const ALL: [Tool; 18] = [Tool::Select, Tool::Area, Tool::Arrow, Tool::Line, Tool::Rect, Tool::Ellipse, Tool::Shape, Tool::Text, Tool::Pencil, Tool::Marker, Tool::Number, Tool::Censor, Tool::Lens, Tool::Eraser, Tool::Fill, Tool::Spotlight, Tool::Crop, Tool::Picker];

    /// The single letter that picks it.
    pub fn letter(self) -> char {
        match self {
            Tool::Select => 'S',
            Tool::Area => 'X',
            Tool::Arrow => 'A',
            Tool::Line => 'L',
            Tool::Rect => 'R',
            Tool::Ellipse => 'O',
            Tool::Shape => 'U',
            Tool::Text => 'T',
            Tool::Pencil => 'P',
            Tool::Marker => 'M',
            Tool::Number => 'N',
            Tool::Censor => 'B',
            Tool::Eraser => 'E',
            Tool::Fill => 'F',
            Tool::Lens => 'G',
            Tool::Spotlight => 'H',
            Tool::Crop => 'C',
            Tool::Picker => 'I',
        }
    }

    pub fn of_letter(c: char) -> Option<Tool> {
        let c = c.to_ascii_uppercase();
        Tool::ALL.into_iter().find(|t| t.letter() == c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CensorMode {
    #[default]
    Pixelate,
    Blur,
    Solid,
}

/// The pixels of a piece cut or copied out of the picture, BGRA, top row first. Shared (items are cloned at every paint and every
/// undo step) and told apart by `id`, so comparing two items never compares pictures.
#[derive(Debug)]
pub struct Bitmap {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Arc<Bitmap> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Bitmap { id: NEXT.fetch_add(1, Ordering::Relaxed), w, h, bgra })
    }
}

impl PartialEq for Bitmap {
    fn eq(&self, o: &Bitmap) -> bool {
        self.id == o.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Arrow(Shape),
    Line(Shape),
    /// A rectangle, an ellipse or a shape: what differs is its form.
    Boxed(Boxed),
    /// `at` is the top-left of the letters' box. `width`: lines wrap there; with `fixed` (the user dragged it) the box is that wide,
    /// else it is as wide as its lines. `md` and `bg`: markdown and the filled background, as chosen when it was made. `layout` is
    /// derived from the others (see [`Item::relayout`]).
    Text { at: PtF, text: String, width: f32, fixed: bool, md: bool, bg: bool, layout: Arc<Layout> },
    Pencil(Vec<PtF>),
    Marker(Vec<PtF>),
    Number { at: PtF, n: u32, arrow: Option<PtF>, label: String, md: bool, layout: Arc<Layout> },
    Censor { r: FRect, mode: CensorMode },
    Spotlight(FRect),
    /// A piece of the picture, pasted or moved; `at` is its top-left and `size` what it is shown at, in whole pixels. `scale` is that
    /// size over the shown part's: kept, because whole pixels of a thin strip would not give it back. The bitmap is never resampled
    /// here: every size is drawn from it.
    Piece { at: PtF, size: (u32, u32), scale: f32, shown: Shown, bitmap: Arc<Bitmap>, look: PieceLook },
    /// What a cut leaves: the item's colour over the rectangle.
    Fill(FRect),
    /// The eraser's stroke, in the item's colour, `width` wide.
    Erase(Vec<PtF>),
    /// A magnifying glass: a disc of radius `width` around `at` that shows what lies under its middle, [`LENS_ZOOM`] times as large,
    /// with a ring in the item's colour.
    Lens { at: PtF },
    /// A background recoloured: only the pixels of `bitmap` with an alpha are laid over the picture, its top-left at `at`.
    Recolour { at: PtF, bitmap: Arc<Bitmap> },
}

/// The part of its bitmap a piece shows, in bitmap pixels: the whole of it until a side is cropped. The bitmap is not cut, so
/// that a side can be brought back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Shown {
    pub fn whole(b: &Bitmap) -> Shown {
        Shown { x: 0, y: 0, w: b.w, h: b.h }
    }

    /// The size it is shown at, in whole pixels.
    pub fn at_scale(self, scale: f32) -> (u32, u32) {
        let side = |n: u32| ((n as f32 * scale).round() as u32).max(1);
        (side(self.w), side(self.h))
    }
}

/// How a piece is formatted. Its border's colour and width are the item's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieceLook {
    pub border: Option<Dash>,
    /// The drop shadow's scale ([`Doc::unit`] when it was turned on); `None`: no shadow.
    pub shadow: Option<f32>,
    /// Of picture, border and shadow together, in percent, [`OPACITY_MIN`] to 100.
    pub opacity: u8,
}

impl Default for PieceLook {
    fn default() -> PieceLook {
        PieceLook { border: None, shadow: None, opacity: 100 }
    }
}

/// One choice of the strip at a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceChoice {
    Border(Option<Dash>),
    Shadow(bool),
    Opacity(u8),
}

impl PieceLook {
    pub fn with(self, choice: PieceChoice, unit: f32) -> PieceLook {
        match choice {
            PieceChoice::Border(border) => PieceLook { border, ..self },
            // (one that is on keeps the scale it has)
            PieceChoice::Shadow(on) => PieceLook { shadow: on.then(|| self.shadow.unwrap_or(unit)), ..self },
            PieceChoice::Opacity(o) => PieceLook { opacity: o.clamp(OPACITY_MIN, 100), ..self },
        }
    }

    /// Whether the choice is the one made, for the mark in the strip.
    pub fn has(self, choice: PieceChoice) -> bool {
        self.with(choice, 1.0) == self
    }
}

/// A piece's shorter side is not resized below this (logical px): its corners could not be told apart.
const MIN_PIECE: f32 = 16.0;

/// A crop handle as it is drawn and grabbed, in logical px around its point: half its thickness, the length of a corner
/// bracket's arms, half the length of a side's bar. [`CROP_REACH`]: how far beside it a press still takes it.
const CROP_T: f32 = 2.5;
const CROP_ARM: f32 = 13.0;
const CROP_BAR: f32 = 8.0;
pub const CROP_REACH: f32 = 5.0;

/// The rectangles a crop handle is made of: a bracket's two arms pointing into the piece, or a side's one bar.
pub fn crop_mark(h: Handle) -> Vec<FRect> {
    let rect = |l: f32, t: f32, r: f32, b: f32| FRect { l, t, r, b };
    let (dx, dy) = match h {
        Handle::N | Handle::S => return vec![rect(-CROP_BAR, -CROP_T, CROP_BAR, CROP_T)],
        Handle::E | Handle::W => return vec![rect(-CROP_T, -CROP_BAR, CROP_T, CROP_BAR)],
        Handle::NW => (1.0, 1.0),
        Handle::NE => (-1.0, 1.0),
        Handle::SE => (-1.0, -1.0),
        Handle::SW => (1.0, -1.0),
    };
    let span = |way: f32, to: f32| if way > 0.0 { (-CROP_T, to) } else { (-to, CROP_T) };
    let arm = |(l, r): (f32, f32), (t, b): (f32, f32)| rect(l, t, r, b);
    vec![arm(span(dx, CROP_ARM), span(dy, CROP_T)), arm(span(dx, CROP_T), span(dy, CROP_ARM))]
}

/// A drop shadow, in units of [`PieceLook::shadow`]: how far it falls right and down, and how soft its edge is on each side.
pub const SHADOW_OFF: f32 = 4.0;
pub const SHADOW_BLUR: f32 = 6.0;

/// What [`Doc::clip`] keeps besides the pixels. `color` and `width` are the border's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copied {
    /// Where it was taken from, or last pasted.
    pub at: PtF,
    pub size: (u32, u32),
    pub scale: f32,
    pub shown: Shown,
    pub look: PieceLook,
    pub color: Color,
    pub width: f32,
}

impl Kind {
    /// A piece at its own size, unformatted.
    pub fn piece(at: PtF, bitmap: Arc<Bitmap>) -> Kind {
        Kind::Piece { at, size: (bitmap.w, bitmap.h), scale: 1.0, shown: Shown::whole(&bitmap), bitmap, look: PieceLook::default() }
    }

    /// An arrow as the tool starts out; [`Doc::new_item`] gives it the document's choices.
    pub fn arrow(a: PtF, b: PtF) -> Kind {
        Kind::Arrow(Shape::new(a, b, Look::of(Tool::Arrow)))
    }

    /// A line as the tool starts out; [`Doc::new_item`] gives it the document's choices.
    pub fn line(a: PtF, b: PtF) -> Kind {
        Kind::Line(Shape::new(a, b, Look::of(Tool::Line)))
    }

    /// A rectangle as the tool starts out; [`Doc::new_item`] gives it the document's choices.
    pub fn rect(r: FRect) -> Kind {
        Kind::Boxed(Boxed::new(r))
    }

    pub fn ellipse(r: FRect) -> Kind {
        Kind::Boxed(Boxed::of(Tool::Ellipse, Form::Ellipse, r))
    }

    /// A shape of the picker, its corners as the entry has them (`unit`: `Doc::unit`).
    pub fn shape(r: FRect, entry: &Entry, unit: f32) -> Kind {
        let mut b = Boxed::of(Tool::Shape, entry.form, r);
        b.look.radius = if entry.rounded { CORNERS[2] * unit } else { 0.0 };
        Kind::Boxed(b)
    }

    /// A text that wraps at `width`; [`Doc::new_item`] gives it the document's markdown and background choice.
    pub fn text(at: PtF, text: &str, width: f32) -> Kind {
        Kind::Text { at, text: text.to_string(), width, fixed: false, md: false, bg: false, layout: Arc::default() }
    }

    /// A numbered marker without a label.
    pub fn number(at: PtF, n: u32, arrow: Option<PtF>) -> Kind {
        Kind::Number { at, n, arrow, label: String::new(), md: false, layout: Arc::default() }
    }

    /// A piece as it was taken: its bitmap, whole, at its own size, unformatted.
    pub fn untouched(&self) -> bool {
        matches!(self, Kind::Piece { size, shown, bitmap, look, .. } if *size == (bitmap.w, bitmap.h) && *shown == Shown::whole(bitmap) && *look == PieceLook::default())
    }

    /// A piece with a border: the only kind of piece a colour or a size says something about.
    pub fn bordered(&self) -> bool {
        matches!(self, Kind::Piece { look, .. } if look.border.is_some())
    }

    /// What hides or replaces a part of the picture. A magnifying glass reads the picture with all of these applied, the later ones
    /// too: enlarged, a part of what was hidden would otherwise show beside it.
    pub fn hides(&self) -> bool {
        // (people black something out with a solid box: enlarged, it must not come back either)
        matches!(self, Kind::Censor { .. } | Kind::Piece { .. } | Kind::Fill(_) | Kind::Erase(_) | Kind::Recolour { .. }) || matches!(self, Kind::Boxed(b) if b.solid() && b.look.opacity == 100)
    }

    /// Pieces, fills, eraser strokes and magnifying glasses change the picture itself: they cover whatever was there before them.
    pub fn covers(&self) -> bool {
        matches!(self, Kind::Piece { .. } | Kind::Fill(_) | Kind::Erase(_) | Kind::Lens { .. })
    }

    /// Part of the picture itself, not a drawing on it. (A censor and a background fill do not cover: they go under the drawings.)
    pub fn is_picture(&self) -> bool {
        self.covers() || matches!(self, Kind::Censor { .. } | Kind::Recolour { .. })
    }
}

/// Where a rectangle is moved in the order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Back,
    Backward,
    Forward,
    Front,
}

impl Layer {
    pub const ALL: [Layer; 4] = [Layer::Back, Layer::Backward, Layer::Forward, Layer::Front];
}

/// The items with the rectangle `id` moved `to`, or `None` when it cannot go that way. The list's order is the paint order, and the
/// rules of [`paint_order`] and [`dim_at`] read it together with the ids, which tell age. So a rectangle only moves past drawings it
/// touches, and never across what covers or recolours the picture where it lies: its older id would read as hidden there. (Every
/// background fill stops it: moved under one, it could not be picked up again.) Censors stay under the drawings.
fn reordered(items: &[Item], id: u32, to: Layer) -> Option<Vec<Item>> {
    let order = paint_order(items);
    let at = order.iter().position(|i| i.id == id)?;
    let mine = parts_of(order[at]);
    let back = matches!(to, Layer::Back | Layer::Backward);
    let beyond: Box<dyn Iterator<Item = &&Item>> = if back { Box::new(order[..at].iter().rev()) } else { Box::new(order[at + 1..].iter()) };
    let mut past = None;
    for it in beyond {
        let touches = touch(&parts_of(it), &mine);
        if matches!(it.kind, Kind::Recolour { .. }) || (it.kind.covers() && touches) {
            break;
        }
        if touches && !it.kind.is_picture() {
            past = Some(it.id);
            if matches!(to, Layer::Backward | Layer::Forward) {
                break;
            }
        }
    }
    let past = past?;
    let mut out = items.to_vec();
    let moved = out.remove(out.iter().position(|i| i.id == id)?);
    let ix = out.iter().position(|i| i.id == past)?;
    out.insert(if back { ix } else { ix + 1 }, moved);
    // (a censor that lay under it must not come over it)
    let censors_below = |list: &[Item]| {
        let order = paint_order(list);
        let at = order.iter().position(|i| i.id == id).unwrap_or(0);
        order[..at].iter().filter(|i| matches!(i.kind, Kind::Censor { .. }) && touch(&parts_of(i), &mine)).map(|i| i.id).collect::<Vec<_>>()
    };
    (censors_below(items) == censors_below(&out)).then_some(out)
}

/// The order the items are drawn in, on the screen and in the file: the order they were made in, except that a censor goes under the
/// drawings, but never under a piece, a fill or an eraser stroke made before it (a pasted piece could otherwise not be censored).
///
/// A background fill is a stencil of the picture of its time, so everything up to the last one is drawn exactly as it stands in the
/// list ([`Doc::recolour`] put it in order). What that lifted over the fill may be older than a cover that stayed below: a censor made
/// after such a cover hid those drawings before the fill (the ids tell), so it still goes over them.
pub fn paint_order<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<&'a Item> {
    let items: Vec<&Item> = items.into_iter().collect();
    let filled = filled_len(&items);
    let mut out = items[..filled].to_vec();
    let mut censor_at = filled;
    for it in &items[filled..] {
        if matches!(it.kind, Kind::Censor { .. }) {
            if let Some(cover) = last_cover_before(items.iter().copied(), it.id)
                && let Some(last) = out[censor_at..].iter().rposition(|i| i.id <= cover)
            {
                censor_at += last + 1;
            }
            out.insert(censor_at, it);
            censor_at += 1;
        } else {
            out.push(it);
            if it.kind.covers() {
                censor_at = out.len();
            }
        }
    }
    out
}

/// How many of `items` are at or before the last background fill.
fn filled_len(items: &[&Item]) -> usize {
    items.iter().rposition(|i| matches!(i.kind, Kind::Recolour { .. })).map_or(0, |i| i + 1)
}

/// The id of the newest cover that is older than the item `id` (ids count up as items are made).
fn last_cover_before<'a>(items: impl IntoIterator<Item = &'a Item>, id: u32) -> Option<u32> {
    items.into_iter().filter(|i| i.kind.covers() && i.id < id).map(|i| i.id).max()
}

/// The items in two parts for a new background fill, each in [`paint_order`]: what is part of the picture and is filled with it, and
/// what goes on top of the fill. Drawings and magnifying glasses go on top, over covers and censors they do not touch; one that
/// something painted later and staying below touches stays too, or what was hidden of it would come back. An arrow between markers
/// that is cut that way keeps both its markers below, and then counts as one that stays.
pub fn split_for_fill<'a>(items: &'a [Item], links: &[Link]) -> (Vec<&'a Item>, Vec<&'a Item>) {
    let order = paint_order(items);
    let filled = filled_len(&order);
    let spotlight = |i: &Item| matches!(i.kind, Kind::Spotlight(_));
    let mut stays: Vec<bool> = order.iter().enumerate().map(|(ix, i)| !spotlight(i) && (ix < filled || (i.kind.is_picture() && !matches!(i.kind, Kind::Lens { .. })))).collect();
    let shapes: Vec<Vec<Part>> = order.iter().map(|i| parts_of(i)).collect();
    // (one that stays may hold what it lies on: until nothing more does)
    loop {
        let mut more = false;
        for ix in (0..order.len()).rev() {
            if !stays[ix] && !spotlight(order[ix]) && (ix + 1..order.len()).any(|k| stays[k] && touch(&shapes[ix], &shapes[k])) {
                stays[ix] = true;
                more = true;
            }
        }
        for (at, link) in place_links(links, &order) {
            let ends: Vec<usize> = (0..order.len()).filter(|k| order[*k].id == link.from || order[*k].id == link.to).collect();
            let shape = arrow_parts(link.start, link.end, link.width);
            if !ends.iter().all(|k| stays[*k]) && (at..order.len()).any(|k| stays[k] && !ends.contains(&k) && touch(&shape, &shapes[k])) {
                ends.iter().for_each(|k| stays[*k] = true);
                more = true;
            }
            if ends.iter().all(|k| stays[*k]) {
                for k in 0..at {
                    if !stays[k] && !spotlight(order[k]) && touch(&shapes[k], &shape) {
                        stays[k] = true;
                        more = true;
                    }
                }
            }
        }
        if !more {
            break;
        }
    }
    let (under, over): (Vec<_>, Vec<_>) = order.into_iter().zip(stays).partition(|(_, stays)| *stays);
    let items = |part: Vec<(&'a Item, bool)>| part.into_iter().map(|(i, _)| i).collect();
    (items(under), items(over))
}

/// Makes a background fill's pixels (BGRA, `w` wide, the top-left at `at`) clear where a magnifying glass of `under`, the lower part of
/// [`split_for_fill`], is drawn. Such a glass stays live under the fill: pixels taken from it would go on showing, enlarged, what is
/// hidden under its middle later. Returns whether the fill still changes anything.
pub fn clear_glasses(bgra: &mut [u8], w: u32, at: PtF, under: &[&Item]) -> bool {
    let glasses = || under.iter().filter_map(|i| if let Kind::Lens { at } = i.kind { Some((at, i.width + lens_ring(i.width) / 2.0 + 1.0)) } else { None });
    let mut changes = false;
    for (i, p) in bgra.chunks_exact_mut(4).enumerate().filter(|(_, p)| p[3] != 0) {
        let (x, y) = (at.0 + (i % w as usize) as f32 + 0.5, at.1 + (i / w as usize) as f32 + 0.5);
        if glasses().any(|(c, r)| (x - c.0).powi(2) + (y - c.1).powi(2) <= r * r) {
            p[3] = 0;
        } else {
            changes = true;
        }
    }
    changes
}

/// Where in [`paint_order`] each arrow between numbered markers goes (before the item at the index): under the markers, but over what
/// changed the picture before the later of its two markers was made, so that only what covers the picture after that covers the arrow
/// too. An arrow with a marker that is not in `order` is left out.
pub fn place_links(links: &[Link], order: &[&Item]) -> Vec<(usize, Link)> {
    let Some(first) = order.iter().filter(|i| matches!(i.kind, Kind::Number { .. })).map(|i| i.id).min() else { return Vec::new() };
    let place = |id: u32| order.iter().position(|i| i.id == id);
    let at = |l: &Link| {
        let later = place(l.from)?.max(place(l.to)?);
        // (and over the drawings that are older than such a cover or than all markers: a fill may have lifted them, so the ids tell)
        let cover = last_cover_before(order.iter().copied(), order[later].id);
        let over = |i: &&Item| i.kind.is_picture() || i.id < first || cover.is_some_and(|c| i.id <= c);
        Some(order[..later].iter().rposition(over).map_or(0, |i| i + 1))
    };
    links.iter().filter_map(|l| Some((at(l)?, *l))).collect()
}

/// [`place_links`] for `part`, a part of `order` in the same order. The places come from the whole: a part alone does not tell what
/// was covered when. An arrow with a marker that is not in the part is left out.
pub fn place_links_in(links: &[Link], order: &[&Item], part: &[Item]) -> Vec<(usize, Link)> {
    let has = |id: u32| part.iter().any(|i| i.id == id);
    let placed = place_links(links, order).into_iter().filter(|(_, l)| has(l.from) && has(l.to));
    placed.map(|(at, l)| (order[..at].iter().filter(|i| has(i.id)).count(), l)).collect()
}

/// A part of what an item paints, to tell whether two items touch: a stroke with round ends (its half width last), or a box.
#[derive(Clone, Copy, Debug)]
enum Part {
    Stroke(PtF, PtF, f32),
    Area(FRect),
}

impl Part {
    fn bounds(&self) -> FRect {
        match self {
            Part::Stroke(a, b, half) => FRect::from_pts(*a, *b).inflate(*half),
            Part::Area(r) => *r,
        }
    }
}

/// Whether two items may share a pixel, soft edges included (rather yes than no).
fn touch(a: &[Part], b: &[Part]) -> bool {
    const EDGE: f32 = 2.0;
    let near = |p: &FRect, q: &FRect| p.l - EDGE <= q.r && q.l - EDGE <= p.r && p.t - EDGE <= q.b && q.t - EDGE <= p.b;
    let b: Vec<(Part, FRect)> = b.iter().map(|p| (*p, p.bounds())).collect();
    a.iter().any(|p| {
        let box_p = p.bounds();
        b.iter().any(|(q, box_q)| {
            near(&box_p, box_q)
                && match (p, q) {
                    (Part::Area(_), Part::Area(_)) => true,
                    (Part::Stroke(a, b, half), Part::Area(r)) | (Part::Area(r), Part::Stroke(a, b, half)) => {
                        let c = [(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)];
                        r.contains(*a) || (0..4).any(|i| segment_gap(*a, *b, c[i], c[(i + 1) % 4]) <= half + EDGE)
                    }
                    (Part::Stroke(a, b, half), Part::Stroke(c, d, other)) => segment_gap(*a, *b, *c, *d) <= half + other + EDGE,
                }
        })
    })
}

/// The distance between the segments `a`-`b` and `c`-`d`.
fn segment_gap(a: PtF, b: PtF, c: PtF, d: PtF) -> f32 {
    let side = |p: PtF, q: PtF, r: PtF| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
        return 0.0;
    }
    dist_to_segment(a, c, d).min(dist_to_segment(b, c, d)).min(dist_to_segment(c, a, b)).min(dist_to_segment(d, a, b))
}

fn arrow_parts(a: PtF, b: PtF, width: f32) -> Vec<Part> {
    let s = arrow_shape(a, b, width);
    let head = FRect::from_pts(s.tip, s.left).union(&FRect::from_pts(s.right, s.right));
    vec![Part::Stroke(a, s.shaft_end, width / 2.0), Part::Area(head.inflate(width / 4.0))]
}

/// A line or an arrow with its ends. (A dashed one whole: a fill that came into its gaps would look like damage.)
fn line_parts(s: &Shape, width: f32) -> Vec<Part> {
    let d = line::drawn(s, width);
    let mut parts: Vec<Part> = d.shaft.windows(2).map(|w| Part::Stroke(w[0], w[1], width / 2.0)).collect();
    parts.extend(d.heads.iter().map(|h| {
        let (points, rim) = match h {
            Head::Filled(v) => (v, line::rim(width) / 2.0),
            Head::Hollow(v) => (v, line::thin(width) / 2.0),
            Head::Open(v) => (v, width / 2.0),
            Head::Disc(c, r) => return Part::Stroke(*c, *c, *r),
        };
        Part::Area(points.iter().fold(FRect::from_pts(points[0], points[0]), |r, p| r.union(&FRect::from_pts(*p, *p))).inflate(rim))
    }));
    if s.label.has_text() {
        parts.push(Part::Area(s.place_label(width).around(4.0 + s.label.edge())));
    }
    parts
}

/// A freehand line as it is drawn: rounded through the middles of its segments (see `raster`), cut into straight pieces.
fn freehand_parts(v: &[PtF], half: f32) -> Vec<Part> {
    let line = |a: PtF, b: PtF| Part::Stroke(a, b, half);
    let (Some(&first), Some(&last)) = (v.first(), v.last()) else { return Vec::new() };
    if v.len() < 3 {
        return vec![line(first, last)];
    }
    let mut out = Vec::new();
    let mut from = first;
    for w in v.windows(2).skip(1) {
        let (bend, to) = (w[0], ((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0));
        let (start, off) = (from, (from.0 - 2.0 * bend.0 + to.0).hypot(from.1 - 2.0 * bend.1 + to.1));
        // (so many pieces that none is further than half a pixel from the curve)
        let n = (off / 2.0).sqrt().ceil().max(1.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let on = |a: f32, b: f32, c: f32| (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
            let p = (on(start.0, bend.0, to.0), on(start.1, bend.1, to.1));
            out.push(line(from, p));
            from = p;
        }
    }
    out.push(line(from, last));
    out
}

/// A filled call-out: its body whole, and its tail and leader by themselves, so that a background fill between body and tip is not
/// held back.
fn callout_parts(b: &Boxed, half: f32) -> Vec<Part> {
    let g = b.geometry();
    let box_of = |v: &[PtF]| v.iter().map(|p| b.to_picture(*p)).map(|p| FRect::from_pts(p, p)).reduce(|a, p| a.union(&p));
    let mut parts: Vec<Part> = g.body.as_deref().and_then(box_of).map(|r| Part::Area(r.inflate(half))).into_iter().collect();
    // (the cloud's puffs, its tail: small circles)
    parts.extend(g.rings.iter().skip(1).filter_map(|r| box_of(r)).map(|r| Part::Area(r.inflate(half))));
    let (rings, lines) = b.edges();
    for v in rings.iter().map(|r| r.iter().chain(r.first()).copied().collect::<Vec<_>>()).chain(lines) {
        parts.extend(v.windows(2).map(|w| Part::Stroke(w[0], w[1], half)));
    }
    // (a bubble's tail is a wedge: its inside is covered by strokes from the tip to its foot)
    if let (Some(tip), Some(ring)) = (b.tip_at(), rings.first())
        && let Some(at) = ring.iter().position(|p| (p.0 - tip.0).abs() < 0.5 && (p.1 - tip.1).abs() < 0.5)
    {
        let (a, z) = (ring[(at + ring.len() - 1) % ring.len()], ring[(at + 1) % ring.len()]);
        let n = ((a.0 - z.0).hypot(a.1 - z.1) / half.max(1.0)).ceil().clamp(1.0, 400.0) as usize;
        parts.extend((0..=n).map(|i| {
            let t = i as f32 / n as f32;
            Part::Stroke(tip, (a.0 + (z.0 - a.0) * t, a.1 + (z.1 - a.1) * t), half)
        }));
    }
    parts
}

/// What the item paints.
fn parts_of(it: &Item) -> Vec<Part> {
    let half = it.width / 2.0;
    match &it.kind {
        Kind::Arrow(s) | Kind::Line(s) => line_parts(s, it.width),
        Kind::Boxed(b) => {
            let sides = |v: &[PtF]| v.windows(2).map(|w| Part::Stroke(w[0], w[1], half)).collect::<Vec<_>>();
            let closed = |v: &[PtF]| v.iter().chain(v.first()).copied().collect::<Vec<_>>();
            // (a filled one whole, as a dashed line: a fill that came into its gaps would look like damage)
            let mut parts: Vec<Part> = if b.filled() && b.form.is_callout() {
                callout_parts(b, half)
            } else if b.filled() {
                vec![Part::Area(b.around().inflate(half))]
            } else if b.is_plain() && b.form == Form::Rect {
                let r = b.r;
                let side = |l, t, r, b| Part::Area(FRect { l, t, r, b }.inflate(half));
                vec![side(r.l, r.t, r.r, r.t), side(r.l, r.b, r.r, r.b), side(r.l, r.t, r.l, r.b), side(r.r, r.t, r.r, r.b)]
            } else {
                let (rings, lines) = b.edges();
                rings.iter().flat_map(|r| sides(&closed(r))).chain(lines.iter().flat_map(|l| sides(l))).collect()
            };
            if let Some(t) = b.text_box(it.width) {
                let corners = [(t.l, t.t), (t.r, t.t), (t.r, t.b), (t.l, t.b)].map(|p| b.to_picture(p));
                let first = FRect::from_pts(corners[0], corners[0]);
                parts.push(Part::Area(corners.iter().fold(first, |a, p| a.union(&FRect::from_pts(*p, *p))).inflate(4.0)));
            }
            parts
        }
        Kind::Pencil(v) | Kind::Erase(v) => freehand_parts(v, half),
        Kind::Marker(v) => freehand_parts(v, half * MARKER_FACTOR),
        // (a glyph may reach a little out of the measured box)
        Kind::Text { .. } => vec![Part::Area(it.bounds().inflate(4.0))],
        Kind::Number { at, arrow, label, layout, .. } => {
            let mut parts = vec![match step_label_pill(*at, it.width, label, layout.width, false) {
                Some(pill) => Part::Area(pill),
                None => Part::Stroke(*at, *at, it.width),
            }];
            parts.extend(arrow.iter().flat_map(|tip| arrow_parts(*at, *tip, number_arrow_width(it.width))));
            parts
        }
        Kind::Lens { at } => vec![Part::Stroke(*at, *at, it.width + lens_ring(it.width) / 2.0)],
        Kind::Censor { .. } | Kind::Piece { .. } | Kind::Fill(_) | Kind::Recolour { .. } => vec![Part::Area(it.bounds())],
        Kind::Spotlight(_) => Vec::new(),
    }
}

/// Where in [`paint_order`] the spotlights' dim goes (before the item at this index; the length: after all): at the first spotlight, but
/// over every piece, fill, eraser stroke, censor and background fill, so that what was moved afterwards is dimmed like the rest of the picture.
pub fn dim_at(order: &[&Item]) -> Option<usize> {
    let first = order.iter().position(|i| matches!(i.kind, Kind::Spotlight(_)))?;
    let changed = order.iter().rposition(|i| i.kind.is_picture()).map_or(0, |i| i + 1);
    // (what was made before a cover is dimmed with it, also when a fill lifted it: the ids tell)
    let cover = order.iter().filter(|i| i.kind.covers()).map(|i| i.id).max();
    let older = order.iter().rposition(|i| cover.is_some_and(|c| i.id <= c)).map_or(0, |i| i + 1);
    Some(first.max(changed).max(older))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub kind: Kind,
    pub color: Color,
    /// The stroke's width; the text's size (its em in pixels); the numbered marker's radius; the censor's strength unit. Device px.
    pub width: f32,
}

/// Stroke widths of the three sizes, in units of [`Doc::unit`] (device px at 100 %).
pub const STROKES: [f32; 3] = [2.5, 4.0, 7.0];
/// The text's em in the three sizes.
pub const TEXT_PX: [f32; 3] = [16.0, 22.0, 32.0];
/// The numbered marker's radius.
pub const NUMBER_R: [f32; 3] = [11.0, 15.0, 21.0];
/// The stroke width of the arrow dragged out of a numbered marker, proportional to its radius.
pub fn number_arrow_width(radius: f32) -> f32 {
    (radius * 0.27).max(2.0)
}
/// The marker (highlighter) is this many times wider than the stroke of the same size, and translucent.
pub const MARKER_FACTOR: f32 = 4.0;
/// How much larger a magnifying glass shows what is under it.
pub const LENS_ZOOM: f32 = 2.0;
/// The width of its ring, for a lens of this radius.
pub fn lens_ring(radius: f32) -> f32 {
    (radius * 0.04).max(2.0)
}
/// How far the picture can be zoomed while working on it.
pub const ZOOM_MAX: f32 = 8.0;
pub const MARKER_ALPHA: f32 = 0.38;
/// How dark a spotlight dims what is outside it.
pub const SPOTLIGHT_DIM: f32 = 0.6;
/// The line height of text, in em.
pub const LINE_HEIGHT: f32 = 1.25;

/// How far the filled background reaches beyond the letters' box, in em: outwards, so switching it does not move them.
pub const BACKGROUND_PAD: f32 = 0.35;
/// How far outside its box a text's width grip sits, in em.
const GRIP_OUT: f32 = 0.35;
/// How strong the letters' colour is on the ground behind inline code.
pub const CODE_GROUND: f32 = 0.16;

/// `typing`: markdown signs are shown. `blocks`: headers and bullets count.
fn lay_out(source: &str, em: f32, width: Option<f32>, md: bool, typing: bool, blocks: bool) -> Arc<Layout> {
    Arc::new(lay_out_in(source, Setting { em: em.round().max(1.0), width, markdown: md, font: TextFont::Normal }, typing, blocks))
}

fn lay_out_in(source: &str, set: Setting, typing: bool, blocks: bool) -> Layout {
    let Some(mut gdi) = crate::annot::gdi_text::Gdi::new() else { return Layout::default() };
    let lines = if set.markdown { markup::parse(source, typing, blocks) } else { markup::plain(source) };
    text_layout::layout(source, &lines, set, &mut gdi)
}

/// The font size of a numbered marker's optional label, in device px.
pub fn step_label_font(radius: f32) -> f32 {
    (radius * 0.95).max(11.0)
}

/// The unified rounded capsule rect for a numbered marker with a label (or while editing its label).
/// Returns `None` when the marker has no label and is not being edited.
pub fn step_label_pill(at: PtF, radius: f32, label: &str, label_width: f32, editing: bool) -> Option<FRect> {
    if label.is_empty() && !editing {
        return None;
    }
    let pad_left = radius * 0.35;
    let pad_right = radius * 0.65;
    let text_w = if label.is_empty() { step_label_font(radius) * 0.6 } else { label_width };
    Some(FRect {
        l: at.0 - radius,
        t: at.1 - radius,
        r: at.0 + radius + pad_left + text_w + pad_right,
        b: at.1 + radius,
    })
}

impl Item {
    /// Places a text's or a label's letters again: after its source, width or size changed, and when typing in it begins or ends
    /// (the markdown signs show only while `typing`).
    pub fn relayout(&mut self, typing: bool) {
        let em = self.width;
        match &mut self.kind {
            // (a rectangle's `width` is its border's; its em is its own)
            Kind::Boxed(b) => {
                b.layout = if b.text.is_empty() && !typing {
                    Arc::default()
                } else {
                    let wide = b.inner(em).width();
                    let set = Setting { em: b.em.round().max(1.0), width: Some(wide), markdown: b.md, font: b.look.font };
                    let mut layout = lay_out_in(&b.text, set, typing, true);
                    layout.align(b.look.ha, wide);
                    Arc::new(layout)
                };
            }
            Kind::Text { text, width, md, layout, .. } => *layout = lay_out(text, em, Some(*width), *md, typing, true),
            // (a line's `width` is its stroke's; its text has its own size, and breaks only where the user did)
            Kind::Arrow(s) | Kind::Line(s) => {
                let l = &mut s.label;
                l.layout = if l.text.is_empty() && !typing {
                    Arc::default()
                } else {
                    let set = Setting { em: l.em.round().max(1.0), width: None, markdown: l.md, font: l.look.font };
                    let mut layout = lay_out_in(&l.text, set, typing, true);
                    let wide = layout.width;
                    layout.align(Align::Middle, wide);
                    Arc::new(layout)
                };
            }
            Kind::Number { label, md, layout, .. } => {
                *layout = if label.is_empty() { Arc::default() } else { lay_out(label, step_label_font(em), None, *md, typing, false) };
            }
            _ => {}
        }
    }

    /// The area the item covers, with its stroke (for the handles' box, hit-testing and the selection frame).
    pub fn bounds(&self) -> FRect {
        let pad = match &self.kind {
            Kind::Marker(_) => self.width * MARKER_FACTOR / 2.0,
            Kind::Arrow(_) | Kind::Line(_) | Kind::Text { .. } | Kind::Number { .. } | Kind::Censor { .. } | Kind::Spotlight(_) | Kind::Piece { .. } | Kind::Fill(_) | Kind::Recolour { .. } => 0.0,
            Kind::Lens { .. } => lens_ring(self.width) / 2.0,
            _ => self.width / 2.0,
        };
        let pts = |v: &[PtF]| {
            let mut it = v.iter();
            let f = it.next().copied().unwrap_or((0.0, 0.0));
            it.fold(FRect::from_pts(f, f), |acc, p| acc.union(&FRect::from_pts(*p, *p)))
        };
        let r = match &self.kind {
            Kind::Arrow(s) | Kind::Line(s) => line_parts(s, self.width).iter().map(Part::bounds).fold(FRect::from_pts(s.a, s.b), |r, p| r.union(&p)),
            Kind::Boxed(b) => b.around(),
            Kind::Spotlight(r) => *r,
            Kind::Censor { r, .. } => *r,
            Kind::Text { at, width, fixed, bg, layout, .. } => {
                let w = if *fixed { *width } else { layout.width.max(self.width * 0.5) };
                let r = FRect { l: at.0, t: at.1, r: at.0 + w, b: at.1 + layout.height.max(self.width * LINE_HEIGHT) };
                if *bg { r.inflate(self.width * BACKGROUND_PAD) } else { r }
            }
            Kind::Pencil(v) | Kind::Marker(v) | Kind::Erase(v) => pts(v),
            Kind::Piece { at, size, look, .. } => {
                let picture = FRect { l: at.0, t: at.1, r: at.0 + size.0 as f32, b: at.1 + size.1 as f32 };
                let framed = if look.border.is_some() { picture.inflate(self.width) } else { picture };
                match look.shadow {
                    Some(u) => framed.union(&framed.translate((SHADOW_OFF * u, SHADOW_OFF * u)).inflate(SHADOW_BLUR * u)),
                    None => framed,
                }
            }
            Kind::Recolour { at, bitmap } => FRect { l: at.0, t: at.1, r: at.0 + bitmap.w as f32, b: at.1 + bitmap.h as f32 },
            Kind::Fill(r) => *r,
            Kind::Lens { at } => FRect::from_pts(*at, *at).inflate(self.width),
            Kind::Number { at, arrow, label, layout, .. } => {
                let disc = step_label_pill(*at, self.width, label, layout.width, false)
                    .unwrap_or(FRect { l: at.0 - self.width, t: at.1 - self.width, r: at.0 + self.width, b: at.1 + self.width });
                if let Some(tip) = arrow {
                    disc.union(&FRect::from_pts(*at, *tip).inflate(number_arrow_width(self.width) / 2.0))
                } else {
                    disc
                }
            }
        };
        r.inflate(pad)
    }

    /// A piece's picture, without its border and shadow: what is picked, resized, kept inside the snip and saved. Of anything else:
    /// [`Item::bounds`].
    pub fn picture_rect(&self) -> FRect {
        match &self.kind {
            Kind::Piece { at, size, .. } => FRect { l: at.0, t: at.1, r: at.0 + size.0 as f32, b: at.1 + size.1 as f32 },
            _ => self.bounds(),
        }
    }

    /// Whether `p` is on the item, within `tol` px.
    pub fn hit(&self, p: PtF, tol: f32) -> bool {
        let half = self.width / 2.0;
        match &self.kind {
            Kind::Arrow(s) | Kind::Line(s) => s.hit(p, self.width, tol),
            // (an outline is picked on its border, so that an item inside a big rectangle can still be picked)
            // (a filled one is picked by its inside too, one with text by its text)
            Kind::Boxed(b) => b.on_border(p, half + tol) || (b.filled() && b.contains(p)) || b.text_box(self.width).is_some_and(|t| t.contains(b.to_local(p))),
            Kind::Text { .. } | Kind::Censor { .. } | Kind::Spotlight(_) => self.bounds().inflate(tol).contains(p),
            Kind::Piece { .. } => self.picture_rect().contains(p),
            Kind::Fill(_) => self.bounds().contains(p),
            // (part of the picture: never picked up)
            Kind::Recolour { .. } => false,
            Kind::Erase(v) => polyline_hit(v, p, half),
            Kind::Lens { at } => ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2)).sqrt() <= self.width + tol,
            Kind::Pencil(v) => polyline_hit(v, p, half + tol),
            Kind::Marker(v) => polyline_hit(v, p, half * MARKER_FACTOR + tol),
            Kind::Number { at, arrow, label, layout, .. } => {
                ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2)).sqrt() <= self.width + tol
                    || arrow.is_some_and(|tip| dist_to_segment(p, *at, tip) <= number_arrow_width(self.width) / 2.0 + tol)
                    || step_label_pill(*at, self.width, label, layout.width, false).is_some_and(|pill| pill.inflate(tol).contains(p))
            }
        }
    }

    /// The same item moved by `d`.
    pub fn moved(&self, d: PtF) -> Item {
        let mv = |p: PtF| (p.0 + d.0, p.1 + d.1);
        let kind = match &self.kind {
            Kind::Arrow(s) => Kind::Arrow(s.translate(d)),
            Kind::Line(s) => Kind::Line(s.translate(d)),
            Kind::Boxed(b) => Kind::Boxed(b.translate(d)),
            Kind::Text { at, text, width, fixed, md, bg, layout } => {
                Kind::Text { at: mv(*at), text: text.clone(), width: *width, fixed: *fixed, md: *md, bg: *bg, layout: layout.clone() }
            }
            Kind::Pencil(v) => Kind::Pencil(v.iter().map(|p| mv(*p)).collect()),
            Kind::Marker(v) => Kind::Marker(v.iter().map(|p| mv(*p)).collect()),
            Kind::Number { at, n, arrow, label, md, layout } => {
                Kind::Number { at: mv(*at), n: *n, arrow: arrow.map(mv), label: label.clone(), md: *md, layout: layout.clone() }
            }
            Kind::Censor { r, mode } => Kind::Censor { r: r.translate(d), mode: *mode },
            Kind::Spotlight(r) => Kind::Spotlight(r.translate(d)),
            // (whole pixels: a piece is pixels)
            Kind::Piece { at, size, scale, shown, bitmap, look } => Kind::Piece { at: ((at.0 + d.0).round(), (at.1 + d.1).round()), size: *size, scale: *scale, shown: *shown, bitmap: bitmap.clone(), look: *look },
            Kind::Fill(r) => Kind::Fill(r.translate(d)),
            Kind::Erase(v) => Kind::Erase(v.iter().map(|p| mv(*p)).collect()),
            Kind::Lens { at } => Kind::Lens { at: mv(*at) },
            Kind::Recolour { at, bitmap } => Kind::Recolour { at: ((at.0 + d.0).round(), (at.1 + d.1).round()), bitmap: bitmap.clone() },
        };
        Item { kind, ..self.clone() }
    }

    /// What the item can be dragged by besides its body: the two ends of a line or an arrow and what it is bent by, the eight handles
    /// of a rectangle. `unit`: see [`Doc::reach_unit`].
    pub fn grips(&self, unit: f32) -> Vec<(Grip, PtF)> {
        match &self.kind {
            Kind::Arrow(s) | Kind::Line(s) => [(Grip::Start, s.a), (Grip::End, s.b)].into_iter().chain(s.handles(unit)).collect(),
            Kind::Number { at, arrow: Some(tip), .. } => vec![(Grip::Start, *at), (Grip::End, *tip)],
            Kind::Text { bg, .. } => {
                let b = self.bounds();
                // (measured from the letters' box, filled or not: the room kept for the background then holds the grip inside the snip)
                let right = if *bg { b.r - self.width * BACKGROUND_PAD } else { b.r };
                // (just outside the box, so that it does not lie on the last letter)
                vec![(Grip::Width, (right + self.width * GRIP_OUT, (b.t + b.b) / 2.0))]
            }
            Kind::Boxed(b) => {
                // (a call-out's tip first: lying on a handle it can still be taken away from it)
                let tip = b.tip_at().filter(|_| b.form.is_callout()).map(|p| (Grip::Tip, p));
                let mut out: Vec<(Grip, PtF)> = tip.into_iter().chain(handle_points(b.r).into_iter().map(|(h, p)| (Grip::Edge(h), b.to_picture(p)))).collect();
                // (on the diagonal inside the top-left corner; a small rectangle has no room for it)
                if b.form == Form::Rect && b.r.width().min(b.r.height()) >= ROUND_MIN * unit {
                    let in_by = b.radius().max(ROUND_IN * unit);
                    out.push((Grip::Round, b.to_picture((b.r.l + in_by, b.r.t + in_by))));
                }
                out
            }
            Kind::Spotlight(r) | Kind::Censor { r, .. } => handle_points(*r).into_iter().map(|(h, p)| (Grip::Edge(h), p)).collect(),
            // (all eight, for crop mode; [`Doc::grips_of`] leaves the sides out otherwise)
            Kind::Piece { .. } => {
                // (corners first: where a small piece has a corner and a side within reach, the corner is taken)
                let (mut corners, sides): (Vec<_>, Vec<_>) = handle_points(self.picture_rect()).into_iter().partition(|(h, _)| matches!(h, Handle::NW | Handle::NE | Handle::SE | Handle::SW));
                corners.extend(sides);
                corners.into_iter().map(|(h, p)| (Grip::Edge(h), p)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The item with one grip dragged to `p` (`square`: Shift, keeps a rectangle square and a line on a 45 degree step).
    pub fn with_grip(&self, grip: Grip, p: PtF, square: bool) -> Item {
        if let (Kind::Text { .. }, Grip::Width) = (&self.kind, grip) {
            let mut it = self.clone();
            let em = self.width;
            if let Kind::Text { at, width, fixed, .. } = &mut it.kind {
                (*width, *fixed) = ((p.0 - em * GRIP_OUT - at.0).max(em), true);
            }
            return it;
        }
        let kind = match (&self.kind, grip) {
            (Kind::Arrow(s), _) => Kind::Arrow(drag_shape(s, grip, p, square)),
            (Kind::Line(s), _) => Kind::Line(drag_shape(s, grip, p, square)),
            (Kind::Number { n, arrow: Some(tip), label, md, layout, .. }, Grip::Start) => Kind::Number {
                at: if square { constrain_line(*tip, p) } else { p },
                n: *n,
                arrow: Some(*tip),
                label: label.clone(),
                md: *md,
                layout: layout.clone(),
            },
            (Kind::Number { at, n, arrow: Some(_), label, md, layout }, Grip::End) => Kind::Number {
                at: *at,
                n: *n,
                arrow: Some(if square { constrain_line(*at, p) } else { p }),
                label: label.clone(),
                md: *md,
                layout: layout.clone(),
            },
            (Kind::Boxed(b), Grip::Edge(h)) => Kind::Boxed(b.resized(h, p, square)),
            (Kind::Spotlight(r), Grip::Edge(h)) => Kind::Spotlight(resize_rect(*r, h, p, square)),
            (Kind::Censor { r, mode }, Grip::Edge(h)) => Kind::Censor { r: resize_rect(*r, h, p, square), mode: *mode },
            (k, _) => k.clone(),
        };
        Item { kind, ..self.clone() }
    }
}

/// A rectangle's corner handle: only from this shorter side on, and at least this far in from the corner (logical px).
const ROUND_MIN: f32 = 48.0;
const ROUND_IN: f32 = 16.0;
/// How far the rotation handle stands off the rectangle's side (logical px).
const ROTATE_OUT: f32 = 24.0;
/// Shift turns in steps of this many degrees.
const ROTATE_STEP: f32 = 15.0;

/// A rectangle's corner or rotation handle dragged from `from` to `p`. Both go by how far the pointer has come, so that nothing
/// jumps at the first movement, wherever the handle stood.
pub fn drag_box(item: &Item, grip: Grip, from: PtF, p: PtF, square: bool) -> Option<Item> {
    let Kind::Boxed(b) = &item.kind else { return None };
    let mut out = b.clone();
    match grip {
        Grip::Tip => {
            let tip = b.tip_at()?;
            out = b.with_tip((tip.0 + p.0 - from.0, tip.1 + p.1 - from.1));
        }
        Grip::Round => {
            // (along the diagonal that goes from the top-left corner to the middle)
            let along = |q: PtF| {
                let q = b.to_local(q);
                (q.0 - b.r.l + q.1 - b.r.t) / 2.0
            };
            out.look.radius = (b.radius() + along(p) - along(from)).clamp(0.0, b.r.width().min(b.r.height()) / 2.0);
        }
        Grip::Rotate => {
            let m = b.middle();
            let heading = |q: PtF| (q.1 - m.1).atan2(q.0 - m.0);
            let mut angle = b.angle + heading(p) - heading(from);
            if square {
                let step = ROTATE_STEP.to_radians();
                angle = (angle / step).round() * step;
            }
            out.angle = angle.rem_euclid(std::f32::consts::TAU);
        }
        _ => return None,
    }
    Some(Item { kind: Kind::Boxed(out), ..item.clone() })
}

fn drag_shape(s: &Shape, grip: Grip, p: PtF, square: bool) -> Shape {
    match grip {
        Grip::Start => Shape { a: if square { constrain_line(s.b, p) } else { p }, ..s.clone() },
        Grip::End => Shape { b: if square { constrain_line(s.a, p) } else { p }, ..s.clone() },
        _ => s.bent(grip, p),
    }
}

/// Which part of an item or of the snip's rectangle is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A call-out's tip.
    Tip,
    /// The right side of a text: how wide it is before it wraps.
    Width,
    Start,
    End,
    /// A bend point of a line.
    Bend(usize),
    /// The middle of a part of a line: dragged, it becomes the bend point of this number.
    NewBend(usize),
    /// An elbow's middle segment.
    Middle,
    /// A rectangle's corner radius.
    Round,
    /// A rectangle's angle.
    Rotate,
    Edge(Handle),
}

/// The eight handles of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

pub fn handle_points(r: FRect) -> [(Handle, PtF); 8] {
    let (mx, my) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
    [(Handle::NW, (r.l, r.t)), (Handle::N, (mx, r.t)), (Handle::NE, (r.r, r.t)), (Handle::E, (r.r, my)), (Handle::SE, (r.r, r.b)), (Handle::S, (mx, r.b)), (Handle::SW, (r.l, r.b)), (Handle::W, (r.l, my))]
}

/// `r` with the handle `h` dragged to `p`. Dragging past the opposite side flips the rectangle (it is normalised). `square` keeps the
/// sides equal for a corner handle.
pub fn resize_rect(r: FRect, h: Handle, p: PtF, square: bool) -> FRect {
    let (mut l, mut t, mut rr, mut b) = (r.l, r.t, r.r, r.b);
    match h {
        Handle::N => t = p.1,
        Handle::S => b = p.1,
        Handle::E => rr = p.0,
        Handle::W => l = p.0,
        Handle::NE => {
            rr = p.0;
            t = p.1;
        }
        Handle::NW => {
            l = p.0;
            t = p.1;
        }
        Handle::SE => {
            rr = p.0;
            b = p.1;
        }
        Handle::SW => {
            l = p.0;
            b = p.1;
        }
    }
    if square && matches!(h, Handle::NE | Handle::NW | Handle::SE | Handle::SW) {
        // the corner opposite the handle stays; the dragged corner goes to the square of the longer side
        let (ax, ay) = match h {
            Handle::NE => (r.l, r.b),
            Handle::NW => (r.r, r.b),
            Handle::SE => (r.l, r.t),
            _ => (r.r, r.t),
        };
        let q = constrain_square((ax, ay), p);
        return FRect::from_pts((ax, ay), q);
    }
    FRect { l: l.min(rr), t: t.min(b), r: l.max(rr), b: t.max(b) }
}

/// How an arrow is drawn: the shaft ends where the head begins, and the head is the filled triangle `tip`, `left`, `right`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowShape {
    pub shaft_end: PtF,
    pub tip: PtF,
    pub left: PtF,
    pub right: PtF,
}

/// The arrow from `a` to `b` with a stroke of `width`. The head grows with the stroke and is never longer than most of a short arrow.
/// The overlay and the file both use this, so the two heads are the same.
pub fn arrow_shape(a: PtF, b: PtF, width: f32) -> ArrowShape {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= f32::EPSILON {
        return ArrowShape { shaft_end: b, tip: b, left: b, right: b };
    }
    let (ux, uy) = (dx / len, dy / len);
    let head = (width * 3.4 + 8.0).min(len * 0.75);
    let half = head * 0.48;
    let base = (b.0 - ux * head, b.1 - uy * head);
    ArrowShape { shaft_end: (b.0 - ux * head * 0.8, b.1 - uy * head * 0.8), tip: b, left: (base.0 - uy * half, base.1 + ux * half), right: (base.0 + uy * half, base.1 - ux * half) }
}

/// A connector arrow between the numbered markers with the ids `from` and `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: u32,
    pub to: u32,
    pub start: PtF,
    pub end: PtF,
    pub color: Color,
    pub width: f32,
}

/// Connector arrows between consecutive numbered markers (`1 -> 2 -> 3`), trimmed to their circle edges.
/// Overlapping or nearly-touching circles are skipped.
pub fn step_links<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<Link> {
    let mut steps: Vec<(u32, PtF, f32, Color, Option<FRect>, u32)> = items
        .into_iter()
        .filter_map(|it| match &it.kind {
            Kind::Number { at, n, label, layout, .. } => Some((*n, *at, it.width, it.color, step_label_pill(*at, it.width, label, layout.width, false), it.id)),
            _ => None,
        })
        .collect();
    steps.sort_by_key(|s| s.0);
    let mut out = Vec::new();
    for pair in steps.windows(2) {
        let (_, a_at, a_w, a_col, a_pill, from) = pair[0];
        let (_, b_at, b_w, _, b_pill, to) = pair[1];
        let (dx, dy) = (b_at.0 - a_at.0, b_at.1 - a_at.1);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > f32::EPSILON {
            let (ux, uy) = (dx / dist, dy / dist);
            // a labeled marker reaches further to its right than its circle: the arrow stops at the pill, not hidden under it
            let a_out = step_exit(a_at, a_w, a_pill, (ux, uy));
            let b_out = step_exit(b_at, b_w, b_pill, (-ux, -uy));
            if dist <= a_out + b_out + 6.0 {
                continue;
            }
            let start = (a_at.0 + ux * (a_out + 2.0), a_at.1 + uy * (a_out + 2.0));
            let end = (b_at.0 - ux * (b_out + 2.0), b_at.1 - uy * (b_out + 2.0));
            let stroke_w = (a_w * 0.18).max(2.0);
            out.push(Link { from, to, start, end, color: a_col, width: stroke_w });
        }
    }
    out
}

/// [`step_links`] without the ids.
#[cfg(test)]
fn step_connectors(items: &[Item]) -> Vec<(PtF, PtF, Color, f32)> {
    step_links(items).into_iter().map(|l| (l.start, l.end, l.color, l.width)).collect()
}

/// How far the ray from a marker's centre along the unit vector `dir` stays inside the marker (its circle, or its label pill).
fn step_exit(at: PtF, radius: f32, pill: Option<FRect>, dir: PtF) -> f32 {
    match pill {
        Some(p) if dir.0 > 0.0 => {
            let side = (p.r - at.0) / dir.0;
            let cap = if dir.1 == 0.0 { f32::INFINITY } else { radius / dir.1.abs() };
            side.min(cap).max(radius)
        }
        _ => radius,
    }
}

/// Splits segment `a -> b` into dash segments of length `dash` separated by `gap`.
pub fn dashed_segments(a: PtF, b: PtF, dash: f32, gap: f32) -> Vec<(PtF, PtF)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= f32::EPSILON || dash <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let step = dash + gap.max(0.0);
    let mut out = Vec::new();
    let mut pos = 0.0;
    while pos < len {
        let end = (pos + dash).min(len);
        out.push(((a.0 + ux * pos, a.1 + uy * pos), (a.0 + ux * end, a.1 + uy * end)));
        pos += step;
    }
    out
}

/// The distance from `p` to the segment `a`-`b`.
pub fn dist_to_segment(p: PtF, a: PtF, b: PtF) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= f32::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let (qx, qy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

fn polyline_hit(v: &[PtF], p: PtF, reach: f32) -> bool {
    match v {
        [] => false,
        [only] => ((p.0 - only.0).powi(2) + (p.1 - only.1).powi(2)).sqrt() <= reach,
        _ => v.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach),
    }
}

/// Shift on a line: the end goes to the nearest of the eight directions at 45 degree steps, the length kept.
pub fn constrain_line(from: PtF, to: PtF) -> PtF {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return to;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let ang = (dy.atan2(dx) / step).round() * step;
    (from.0 + len * ang.cos(), from.1 + len * ang.sin())
}

/// Shift on a rectangle or an ellipse: the far corner goes to where the sides are equal (the longer one wins).
pub fn constrain_square(from: PtF, to: PtF) -> PtF {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let side = dx.abs().max(dy.abs());
    (from.0 + side * dx.signum_or(1.0), from.1 + side * dy.signum_or(1.0))
}

trait SignumOr {
    fn signum_or(self, zero: f32) -> f32;
}
impl SignumOr for f32 {
    fn signum_or(self, zero: f32) -> f32 {
        if self == 0.0 { zero } else { self.signum() }
    }
}

/// What `outer` leaves when the `holes` are taken out of it, as rectangles (the dim of the spotlights: the same for the picture and for
/// the screen, and no fill rule to get wrong when two holes overlap).
pub fn subtract_rects(outer: FRect, holes: &[FRect]) -> Vec<FRect> {
    let mut pieces = vec![outer];
    for h in holes {
        let mut next = Vec::new();
        for p in pieces {
            let Some(i) = p.intersect(h) else {
                next.push(p);
                continue;
            };
            // the four bands around the intersection
            for q in [FRect { l: p.l, t: p.t, r: p.r, b: i.t }, FRect { l: p.l, t: i.b, r: p.r, b: p.b }, FRect { l: p.l, t: i.t, r: i.l, b: i.b }, FRect { l: i.r, t: i.t, r: p.r, b: i.b }] {
                if q.width() > 0.0 && q.height() > 0.0 {
                    next.push(q);
                }
            }
        }
        pieces = next;
    }
    pieces
}

// ------------------------------------------------------------------------------------------------------------------ the document

/// One state of the history: what an undo brings back.
#[derive(Clone, Debug)]
struct Snap {
    sel: Rect,
    items: Vec<Item>,
    next_id: u32,
}

const HISTORY: usize = 100;

/// One typing session. It is one step of the document's history, taken when it begins; inside it the editor has its own.
#[derive(Clone, Debug)]
struct Typing {
    id: u32,
    editor: Editor,
    /// The item was made by this session (an empty one is dropped, and the history entry of its making with it).
    fresh: bool,
    /// Tells this typing from every other, for what arrives late (a paste).
    session: u32,
    /// The x that Up and Down keep to, from the first of them.
    goal: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Doc {
    /// The snip's rectangle in the virtual screen.
    pub sel: Rect,
    /// The virtual screen: the rectangle may not leave it.
    pub limit: Rect,
    /// Device pixels per logical pixel where the snip began.
    pub unit: f32,
    pub items: Vec<Item>,
    next_id: u32,
    pub selected: Option<u32>,
    pub tool: Tool,
    pub color: Color,
    /// The colour the picker took last (the "custom" swatch).
    pub custom: Option<Color>,
    /// 0, 1 or 2: the three sizes.
    pub size: usize,
    pub censor: CensorMode,
    /// What the next arrow and the next line look like, and their texts.
    looks: [Look; 2],
    label_looks: [LabelLook; 2],
    /// What the next rectangle, ellipse and shape look like.
    box_looks: [BoxLook; 3],
    /// The entry of the picker chosen last: what the Shapes tool draws.
    pub shape: &'static Entry,
    /// Whether consecutive numbered markers (`1 -> 2 -> 3`) are linked with dashed connector arrows.
    pub connect_steps: bool,
    /// The item being drawn now (not in `items` until the button comes up).
    pub draft: Option<Item>,
    /// The rectangle the crop tool is dragging (the snip's rectangle becomes it when the button comes up).
    pub crop_draft: Option<FRect>,
    /// The box the fill tool is dragging (what has its colour is filled when the button comes up).
    pub fill_draft: Option<FRect>,
    /// Whether texts and labels made now take markdown, and whether texts made now stand on a filled background.
    pub markdown: bool,
    pub background: bool,
    /// How many typings have begun.
    typings: u32,
    /// The text or marker label being typed into, with its editor.
    typing: Option<Typing>,
    /// The rectangle chosen with the area tool.
    pub area: Option<FRect>,
    /// The piece last copied or cut. Not part of the history.
    pub clip: Option<(Arc<Bitmap>, Copied)>,
    /// What the pieces inserted or lifted from now on look like.
    pub piece_look: PieceLook,
    /// The piece in crop mode. Not part of the history; ask [`Doc::cropping`], which knows whether it still counts.
    pub crop: Option<u32>,
    /// How far the view is zoomed in (1: not at all): a click's reach is as many times smaller in the picture.
    pub zoom: f32,
    /// The item being moved by the arrow keys and the history's length then: further presses are the same step.
    nudged: Option<(u32, usize)>,
    /// The colour the next eraser stroke gets: what surrounds the place where it starts.
    pub erase_color: Color,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
}

impl Doc {
    pub fn new(sel: Rect, limit: Rect, unit: f32, color: Color) -> Doc {
        let unit = if unit.is_finite() && unit > 0.0 { unit } else { 1.0 };
        Doc {
            sel,
            limit,
            unit,
            items: Vec::new(),
            next_id: 1,
            selected: None,
            tool: Tool::Select,
            color,
            custom: None,
            size: 1,
            censor: CensorMode::Pixelate,
            looks: [Look::of(Tool::Arrow), Look::of(Tool::Line)],
            label_looks: [LabelLook::default(); 2],
            box_looks: [BoxLook::default(); 3],
            shape: shapes::first_entry(),
            connect_steps: false,
            draft: None,
            crop_draft: None,
            fill_draft: None,
            markdown: false,
            background: false,
            typing: None,
            typings: 0,
            area: None,
            clip: None,
            piece_look: PieceLook::default(),
            crop: None,
            zoom: 1.0,
            nudged: None,
            erase_color: Color(255, 255, 255),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The reach of a click on a thin thing, device px.
    pub fn tolerance(&self) -> f32 {
        6.0 * self.reach_unit()
    }

    /// [`Doc::unit`] for what the pointer can reach: smaller in the picture while the view is zoomed in.
    pub fn reach_unit(&self) -> f32 {
        self.unit / self.zoom.max(1.0)
    }

    pub fn sel_f(&self) -> FRect {
        FRect::of(self.sel)
    }

    /// While typing, the editor's history is the one undo and redo go through.
    pub fn can_undo(&self) -> bool {
        self.typing.as_ref().map_or(!self.undo.is_empty(), |t| t.editor.can_undo())
    }
    /// How many steps an undo can go back.
    #[cfg(test)]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
    pub fn can_redo(&self) -> bool {
        self.typing.as_ref().map_or(!self.redo.is_empty(), |t| t.editor.can_redo())
    }

    fn snap(&self) -> Snap {
        Snap { sel: self.sel, items: self.items.clone(), next_id: self.next_id }
    }

    /// Call BEFORE a change: what is now becomes the state an undo returns to, and what was undone can no longer be redone.
    pub fn push_undo(&mut self) {
        let s = self.snap();
        self.undo.push(s);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.nudged = None;
    }

    fn restore(&mut self, s: Snap) {
        self.sel = s.sel;
        self.items = s.items;
        self.next_id = s.next_id;
        self.draft = None;
        self.crop_draft = None;
        self.fill_draft = None;
        self.typing = None;
        self.area = None;
        self.nudged = None;
        // (gone, or covered by a fill that came back: the arrow keys and Delete must not act on it)
        if self.selected.is_some_and(|id| self.items.iter().position(|i| i.id == id).is_none_or(|ix| self.filled_over(ix))) {
            self.selected = None;
        }
    }

    pub fn undo(&mut self) -> bool {
        if self.typing.is_some() {
            return self.edit(Editor::undo);
        }
        let Some(prev) = self.undo.pop() else { return false };
        let now = self.snap();
        self.redo.push(now);
        self.restore(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.typing.is_some() {
            return self.edit(Editor::redo);
        }
        let Some(next) = self.redo.pop() else { return false };
        let now = self.snap();
        self.undo.push(now);
        self.restore(next);
        true
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The item `id` is now `item` (a drag of it; the history step is the caller's).
    pub fn replace_item(&mut self, id: u32, item: Item) {
        let Some(ix) = self.items.iter().position(|i| i.id == id) else { return };
        self.items[ix] = item;
        self.censor_over_fills(id);
    }

    /// Call after any change to an item: a censor goes after the last background fill. A fill is a stencil made from the picture of
    /// its time, clear where the text was and opaque with the censor as it was then: a censor left under it would not hide text it is
    /// moved onto, and strengthened, traces of the weaker one would stay on top of it.
    fn censor_over_fills(&mut self, id: u32) {
        let Some(ix) = self.items.iter().position(|i| i.id == id && matches!(i.kind, Kind::Censor { .. })) else { return };
        // (after what the fill lifted too, where the censor hid it before: see `paint_order`)
        let cover = last_cover_before(&self.items, id);
        if self.filled_over_at(ix)
            && let Some(last) = self.items.iter().rposition(|i| matches!(i.kind, Kind::Recolour { .. }) || cover.is_some_and(|c| i.id <= c))
        {
            let it = self.items.remove(ix);
            self.items.insert(last, it);
        }
    }

    /// Whether a background fill was made over the item at `ix`.
    fn filled_over_at(&self, ix: usize) -> bool {
        self.items[ix + 1..].iter().any(|i| matches!(i.kind, Kind::Recolour { .. }))
    }

    /// Whether the item at `ix` is part of a filled picture (see [`split_for_fill`]): moved, it would slide under the fill and leave a
    /// ghost. (Not a censor: it goes over the fill when it is changed.)
    fn filled_over(&self, ix: usize) -> bool {
        !matches!(self.items[ix].kind, Kind::Censor { .. }) && self.filled_over_at(ix)
    }

    /// The arrows between the numbered markers, when they are shown.
    pub fn links(&self) -> Vec<Link> {
        if self.connect_steps { step_links(&self.items) } else { Vec::new() }
    }

    /// The same with their places in `part`, some of the items in [`paint_order`].
    pub fn links_in(&self, part: &[Item]) -> Vec<(usize, Link)> {
        place_links_in(&self.links(), &paint_order(&self.items), part)
    }

    /// The handle of the snip's own rectangle near `p`, if any (the nearest of the eight, within reach).
    pub fn sel_handle_at(&self, p: PtF) -> Option<Handle> {
        let reach = 7.0 * self.unit;
        handle_points(self.sel_f())
            .into_iter()
            .map(|(h, q)| (h, (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)))
            .filter(|(_, d2)| *d2 <= reach * reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(h, _)| h)
    }

    /// The snip's rectangle becomes `r`, kept inside the virtual screen and at least a few pixels each way. A step of the history is the
    /// caller's.
    pub fn set_sel(&mut self, r: FRect) {
        const MIN: i32 = 8;
        let mut q = Rect::new(r.l.round() as i32, r.t.round() as i32, r.r.round() as i32, r.b.round() as i32).intersect(&self.limit);
        if q.is_empty() {
            return;
        }
        if q.width() < MIN {
            q.right = (q.left + MIN).min(self.limit.right);
            q.left = q.right - MIN;
        }
        if q.height() < MIN {
            q.bottom = (q.top + MIN).min(self.limit.bottom);
            q.top = q.bottom - MIN;
        }
        self.sel = q;
    }

    fn item_mut(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Whether a grip of the selected item is within reach of `p` (the corners of an ellipse lie off its outline).
    pub fn grip_at(&self, p: PtF) -> bool {
        let reach = 7.0 * self.reach_unit();
        let selected = self.selected.and_then(|id| self.item(id));
        selected.is_some_and(|it| self.grips_of(it).into_iter().any(|(_, q)| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) <= reach * reach))
    }

    /// The item's grips where they can be reached: a curve may swing out of the snip, or a line pass under one of the snip's own
    /// handles, which come first. The handle that bends it then stands a little further inside; every other one is on its line.
    pub fn grips_of(&self, it: &Item) -> Vec<(Grip, PtF)> {
        let (sel, unit) = (self.sel_f(), self.reach_unit());
        let s = sel.inflate(-(20.0 * unit).min(sel.width() / 2.0).min(sel.height() / 2.0));
        let reachable = |p: PtF| sel.contains(p) && (self.zoom > 1.0 || self.sel_handle_at(p).is_none());
        let inside = |(g, p): (Grip, PtF)| if matches!(g, Grip::NewBend(_) | Grip::Tip) && !reachable(p) { (g, (p.0.clamp(s.l, s.r), p.1.clamp(s.t, s.b))) } else { (g, p) };
        let mut out: Vec<(Grip, PtF)> = it.grips(unit).into_iter().map(inside).collect();
        // (outside crop mode a piece is resized by its corners; the sides are the crop's)
        if matches!(it.kind, Kind::Piece { .. }) && self.cropping() != Some(it.id) {
            out.retain(|(g, _)| !matches!(g, Grip::Edge(Handle::N | Handle::E | Handle::S | Handle::W)));
        }
        // (a line's text wins over what bends it in the middle of a part)
        if let Kind::Arrow(s) | Kind::Line(s) = &it.kind
            && s.label.has_text()
        {
            let at = s.place_label(it.width);
            out.retain(|(g, p)| !(matches!(g, Grip::NewBend(_) | Grip::Middle) && at.contains(*p, 2.0 * unit)));
        }
        if let Kind::Boxed(b) = &it.kind {
            // (outside the top side; else, where that cannot be reached, outside the bottom one, else inside the top one)
            let (x, out_by) = (b.middle().0, ROTATE_OUT * unit);
            let places = [(x, b.r.t - out_by), (x, b.r.b + out_by), (x, b.r.t + out_by)].map(|p| b.to_picture(p));
            out.push((Grip::Rotate, places.into_iter().find(|p| reachable(*p)).unwrap_or(places[2])));
        }
        out
    }

    /// The state of the background switch, `None` when there is none: the selected text's, else what the next text gets.
    pub fn background_shown(&self) -> Option<bool> {
        match self.selected.and_then(|id| self.item(id)).map(|i| &i.kind) {
            Some(Kind::Text { bg, .. }) => Some(*bg),
            _ => (self.tool == Tool::Text).then_some(self.background),
        }
    }

    pub fn toggle_background(&mut self) {
        let Some(on) = self.background_shown().map(|on| !on) else { return };
        self.background = on;
        let Some(id) = self.selected.filter(|id| matches!(self.item(*id).map(|i| &i.kind), Some(Kind::Text { .. }))) else { return };
        self.step_for(id);
        if let Some(Kind::Text { bg, .. }) = self.item_mut(id).map(|i| &mut i.kind) {
            *bg = on;
        }
    }

    /// The selected text, when `p` is on its width grip.
    pub fn width_grip_at(&self, p: PtF) -> Option<u32> {
        let reach = 7.0 * self.reach_unit();
        let it = self.selected.and_then(|id| self.item(id))?;
        let near = |q: PtF| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) <= reach * reach;
        it.grips(self.reach_unit()).into_iter().any(|(g, q)| g == Grip::Width && near(q)).then_some(it.id)
    }

    /// Whether `p` is inside the text or marker label that is being typed.
    pub fn in_open_text(&self, p: PtF) -> bool {
        let Some(it) = self.editing().and_then(|id| self.item(id)) else { return false };
        match &it.kind {
            Kind::Text { .. } => it.bounds().inflate(2.0 * self.reach_unit()).contains(p),
            Kind::Number { at, label, layout, .. } => step_label_pill(*at, it.width, label, layout.width, true).is_some_and(|r| r.contains(p)),
            // (inside the border; the border and the handles end the typing and are dragged)
            Kind::Boxed(b) => {
                let q = b.to_local(p);
                let in_by = it.width / 2.0 + self.tolerance();
                let inside = if b.form == Form::Rect { b.r.inflate(-in_by).contains(q) } else { b.in_body(p) && !b.on_border(p, in_by) };
                inside || b.text_box(it.width).is_some_and(|t| t.contains(q))
            }
            Kind::Arrow(s) | Kind::Line(s) => s.place_label(it.width).contains(p, 2.0 * self.reach_unit()),
            _ => false,
        }
    }

    /// The source position of the open text's letter boundary nearest to `p`.
    pub fn text_position(&self, p: PtF) -> Option<usize> {
        let it = self.editing().and_then(|id| self.item(id))?;
        let (origin, layout, p) = match &it.kind {
            Kind::Text { at, layout, .. } => (*at, layout, p),
            Kind::Number { at, layout, .. } => ((at.0 + it.width * 1.35, at.1 - layout.height / 2.0), layout, p),
            Kind::Boxed(b) => (b.text_origin(it.width), &b.layout, b.to_local(p)),
            Kind::Arrow(s) | Kind::Line(s) => {
                let at = s.place_label(it.width);
                (at.origin(), &s.label.layout, at.to_local(p))
            }
            _ => return None,
        };
        Some(layout.position_at(p.0 - origin.0.round(), p.1 - origin.1.round()))
    }

    /// The width grip was dragged to `p`. While typing it is part of the typing's one history step.
    pub fn drag_width(&mut self, id: u32, p: PtF) {
        let typing = self.editing() == Some(id);
        let right = self.sel_f().r;
        let Some(mut it) = self.item(id).map(|i| i.with_grip(Grip::Width, p, false)) else { return };
        // (no wider than to the snip's right edge)
        // (the background's room stays free also while it is off: switching it on then cuts and rewraps nothing)
        if let Kind::Text { at, width, .. } = &mut it.kind {
            *width = width.min((right - it.width * BACKGROUND_PAD - at.0).max(it.width));
        }
        it.relayout(typing);
        self.replace_item(id, it);
    }

    /// The item under `p`, the topmost.
    pub fn top_hit(&self, p: PtF) -> Option<u32> {
        let tol = self.tolerance();
        // (a hole or an eraser stroke is not picked up, and neither is what lies under it)
        let (mut ix, mut it) = self.items.iter().enumerate().rev().find(|(_, i)| i.hit(p, tol))?;
        // (a fill puts a spotlight after the newer things that stayed below: they are still on top of it, and hit first)
        if matches!(it.kind, Kind::Spotlight(_))
            && let Some(newer) = self.items[..ix].iter().enumerate().rev().find(|(_, i)| i.id > it.id && i.hit(p, tol))
        {
            (ix, it) = newer;
        }
        // (nor what a background fill has covered, see `filled_over`)
        (!self.filled_over(ix) && !matches!(it.kind, Kind::Fill(_) | Kind::Erase(_))).then_some(it.id)
    }

    /// The width a new item of the current tool gets.
    pub fn new_width(&self) -> f32 {
        let ix = self.size.min(2);
        match self.tool {
            Tool::Text => TEXT_PX[ix] * self.unit,
            Tool::Number => NUMBER_R[ix] * self.unit,
            Tool::Censor => [8.0, 14.0, 24.0][ix] * self.unit,
            Tool::Eraser => [12.0, 28.0, 60.0][ix] * self.unit,
            Tool::Lens => [50.0, 80.0, 130.0][ix] * self.unit,
            _ => STROKES[ix] * self.unit,
        }
    }

    fn make_item(&mut self, kind: Kind) -> Item {
        let id = self.next_id;
        self.next_id += 1;
        let color = if matches!(kind, Kind::Erase(_)) { self.erase_color } else { self.color };
        let mut kind = kind;
        match &mut kind {
            Kind::Text { md, bg, .. } => (*md, *bg) = (self.markdown, self.background),
            Kind::Number { md, .. } => *md = self.markdown,
            Kind::Arrow(s) => (s.look, s.label) = (self.looks[0], new_label(self.label_looks[0], self.markdown, self.unit)),
            Kind::Line(s) => (s.look, s.label) = (self.looks[1], new_label(self.label_looks[1], self.markdown, self.unit)),
            Kind::Boxed(b) => {
                // (a shape's corners are its own, from its entry)
                let radius = b.look.radius;
                b.look = box_ix(b.tool).map_or(b.look, |i| self.box_looks[i]);
                if b.tool == Tool::Shape {
                    b.look.radius = radius;
                }
                (b.em, b.md) = (b.look.size.em(self.unit), self.markdown);
            }
            _ => {}
        }
        let width = match &mut kind {
            // (a piece's width is its border's: as wide as a rectangle's, whatever tool is on)
            Kind::Piece { look, .. } => {
                *look = self.piece_look;
                STROKES[self.size.min(2)] * self.unit
            }
            _ => self.new_width(),
        };
        let mut item = Item { id, kind, color, width };
        item.relayout(false);
        item
    }

    /// Takes a bend point out of the line `id`, as one history step. False when `grip` is not one.
    pub fn remove_bend(&mut self, id: u32, grip: Grip) -> bool {
        let Grip::Bend(ix) = grip else { return false };
        if !matches!(self.item(id).map(|i| &i.kind), Some(Kind::Arrow(s) | Kind::Line(s)) if ix < s.bends.len()) {
            return false;
        }
        self.push_undo();
        if let Some(Item { kind: Kind::Arrow(s) | Kind::Line(s), .. }) = self.item_mut(id) {
            s.bends.remove(ix);
        }
        true
    }

    /// A new item with the current style, not yet in the list (for a draft). Ids come from the document so they stay unique.
    pub fn new_item(&mut self, kind: Kind) -> Item {
        self.make_item(kind)
    }

    /// Puts a finished item on top, as one history step. Returns its id.
    pub fn add(&mut self, item: Item) -> u32 {
        self.push_undo();
        let id = item.id;
        self.items.push(item);
        id
    }

    /// The next number of a numbered marker: one more than the highest on the picture.
    pub fn next_number(&self) -> u32 {
        self.items.iter().filter_map(|i| if let Kind::Number { n, .. } = i.kind { Some(n) } else { None }).max().unwrap_or(0) + 1
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected else { return false };
        if self.item(id).is_none() {
            return false;
        }
        self.finish_edit();
        self.push_undo();
        self.items.retain(|i| i.id != id);
        self.selected = None;
        true
    }

    // ---- pieces of the picture

    /// The selected item, when it is a piece: its pixels and what is kept with them.
    pub fn selected_piece(&self) -> Option<(Arc<Bitmap>, Copied)> {
        let it = self.item(self.selected?)?;
        match &it.kind {
            Kind::Piece { at, size, scale, shown, bitmap, look } => Some((bitmap.clone(), Copied { at: *at, size: *size, scale: *scale, shown: *shown, look: *look, color: it.color, width: it.width })),
            _ => None,
        }
    }

    /// What is kept of an area copied from `at`: the pieces' look of now.
    pub fn copied_area(&self, at: PtF, bitmap: &Bitmap) -> Copied {
        Copied { at, size: (bitmap.w, bitmap.h), scale: 1.0, shown: Shown::whole(bitmap), look: self.piece_look, color: self.color, width: STROKES[self.size.min(2)] * self.unit }
    }

    /// How far `item` may move of the wanted `d`: a piece stays inside the snip (one larger than the snip moves freely).
    pub fn keep_inside(&self, item: &Item, d: PtF) -> PtF {
        if !matches!(item.kind, Kind::Piece { .. }) {
            return d;
        }
        let (b, sel) = (item.picture_rect(), self.sel_f());
        let keep = |v: f32, lo: f32, hi: f32| if lo <= hi { v.clamp(lo, hi) } else { v };
        (keep(d.0, sel.l - b.l, sel.r - b.r), keep(d.1, sel.t - b.t, sel.b - b.b))
    }

    /// The piece `item` with the corner `h` dragged from `from` to `p`: its shape kept and the opposite corner fixed. It goes by how
    /// far the pointer has come, so that nothing jumps at the first movement. Not smaller than can be grabbed, not beyond the snip.
    pub fn resized_piece(&self, item: &Item, h: Handle, from: PtF, p: PtF) -> Item {
        let mut out = item.clone();
        let Kind::Piece { at, size, scale, shown, .. } = &mut out.kind else { return out };
        let r = item.picture_rect();
        let (left, top) = (matches!(h, Handle::NW | Handle::SW), matches!(h, Handle::NW | Handle::NE));
        let anchor = (if left { r.r } else { r.l }, if top { r.b } else { r.t });
        let (wide, high) = (r.width() + if left { from.0 - p.0 } else { p.0 - from.0 }, r.height() + if top { from.1 - p.1 } else { p.1 - from.1 });
        // one scale for both sides, from the shown pixels: sizes do not drift, and its own size is its own pixels again
        let (bw, bh) = (shown.w as f32, shown.h as f32);
        let sel = self.sel_f();
        let room = (if left { anchor.0 - sel.l } else { sel.r - anchor.0 }, if top { anchor.1 - sel.t } else { sel.b - anchor.1 });
        let most = (room.0 / bw).min(room.1 / bh).max(0.0);
        // (one that is smaller than the minimum already may stay that small)
        let least = (MIN_PIECE * self.reach_unit() / bw.min(bh)).min(r.width() / bw).min(1.0).min(most);
        *scale = (wide / bw).max(high / bh).clamp(least, most);
        *size = shown.at_scale(*scale);
        *at = (if left { anchor.0 - size.0 as f32 } else { anchor.0 }, if top { anchor.1 - size.1 as f32 } else { anchor.1 });
        out
    }

    /// The piece `item` with the crop handle `h` dragged from `from` to `p`: a side moves its edge, a corner both of its edges,
    /// over a picture that stays where it is at the size it has. Inward hides, outward brings back, up to the whole bitmap and not
    /// beyond the snip.
    pub fn cropped_piece(&self, item: &Item, h: Handle, from: PtF, p: PtF) -> Item {
        let edges: &[Handle] = match h {
            Handle::NW => &[Handle::N, Handle::W],
            Handle::NE => &[Handle::N, Handle::E],
            Handle::SE => &[Handle::S, Handle::E],
            Handle::SW => &[Handle::S, Handle::W],
            Handle::N => &[Handle::N],
            Handle::E => &[Handle::E],
            Handle::S => &[Handle::S],
            Handle::W => &[Handle::W],
        };
        edges.iter().fold(item.clone(), |item, edge| self.cropped_edge(&item, *edge, from, p))
    }

    /// The piece `item` with the picture under its frame slid by the drag from `from` to `p`, up to the picture's edges.
    pub fn slid_piece(&self, item: &Item, from: PtF, p: PtF) -> Item {
        let mut out = item.clone();
        let Kind::Piece { scale, shown, bitmap, .. } = &mut out.kind else { return out };
        // (the picture follows the pointer, so the frame's place on it goes the other way)
        let slid = |start: u32, len: u32, whole: u32, by: f32| (start as f32 - by / *scale).round().clamp(0.0, (whole - len) as f32) as u32;
        (shown.x, shown.y) = (slid(shown.x, shown.w, bitmap.w, p.0 - from.0), slid(shown.y, shown.h, bitmap.h, p.1 - from.1));
        out
    }

    /// The selected piece, when it is in crop mode.
    pub fn cropping(&self) -> Option<u32> {
        let id = self.crop.filter(|id| self.selected == Some(*id))?;
        matches!(self.item(id)?.kind, Kind::Piece { .. }).then_some(id)
    }

    /// Crop mode on or off for the selected piece.
    pub fn toggle_crop(&mut self) {
        self.crop = if self.cropping().is_some() { None } else { self.piece_shown().map(|(id, _)| id) };
    }

    fn cropped_edge(&self, item: &Item, h: Handle, from: PtF, p: PtF) -> Item {
        let mut out = item.clone();
        let Kind::Piece { at, size, scale, shown, bitmap, .. } = &mut out.kind else { return out };
        let scale = *scale;
        let (r, sel) = (item.picture_rect(), self.sel_f());
        let across = matches!(h, Handle::E | Handle::W);
        // how far the edge is dragged outward, and how far the snip lets the piece reach from its opposite edge
        let (pull, room) = match h {
            Handle::W => (from.0 - p.0, r.r - sel.l),
            Handle::E => (p.0 - from.0, sel.r - r.l),
            Handle::N => (from.1 - p.1, r.b - sel.t),
            _ => (p.1 - from.1, sel.b - r.t),
        };
        let (start, len, whole) = if across { (shown.x, shown.w, bitmap.w) } else { (shown.y, shown.h, bitmap.h) };
        let near = matches!(h, Handle::W | Handle::N);
        let hidden = if near { start } else { whole - start - len };
        let most = (len + hidden).min(((room / scale).floor() as u32).max(len));
        // (one that is smaller than the minimum already may stay that small)
        let least = ((MIN_PIECE * self.reach_unit() / scale).ceil() as u32).clamp(1, len);
        let now = ((len as f32 + pull / scale).round().max(0.0) as u32).clamp(least, most);
        if now == len {
            return out;
        }
        let start = if near { start + len - now } else { start };
        if across {
            (shown.x, shown.w) = (start, now);
        } else {
            (shown.y, shown.h) = (start, now);
        }
        *size = shown.at_scale(scale);
        if near && across {
            at.0 = r.r - size.0 as f32;
        } else if near {
            at.1 = r.b - size.1 as f32;
        }
        out
    }

    /// A press begins something new: the next arrow key is its own step.
    pub fn end_nudge(&mut self) {
        self.nudged = None;
    }

    /// The arrow keys move the selected item by `d`. A run of presses is one step, together with the lift that began it.
    pub fn nudge(&mut self, d: PtF) -> bool {
        let Some(item) = self.selected.and_then(|id| self.item(id)).cloned() else { return false };
        self.finish_edit();
        let d = self.keep_inside(&item, d);
        if d == (0.0, 0.0) {
            return false;
        }
        if self.nudged != Some((item.id, self.undo.len())) {
            self.push_undo();
        }
        self.replace_item(item.id, item.moved(d));
        self.nudged = Some((item.id, self.undo.len()));
        true
    }

    /// The step just taken (a lift) and the arrow keys that follow it are one.
    pub fn nudge_goes_on(&mut self) {
        self.nudged = self.selected.map(|id| (id, self.undo.len()));
    }

    fn push_item(&mut self, kind: Kind, color: Color) -> u32 {
        let mut item = self.make_item(kind);
        item.color = color;
        let id = item.id;
        self.items.push(item);
        id
    }

    /// The area is emptied: `fill` over it, one step.
    pub fn clear_area(&mut self, r: FRect, fill: Color) {
        self.finish_edit();
        self.push_undo();
        self.push_item(Kind::Fill(r), fill);
        self.area = None;
        self.selected = None;
    }

    /// A background in a new colour (the changed pixels of `bitmap`, its top-left at `at`) is put on the picture, under the
    /// drawings (see [`split_for_fill`]): one step.
    #[cfg(test)]
    pub fn recolour(&mut self, at: PtF, bitmap: Arc<Bitmap>) {
        self.finish_edit();
        let (under, over) = split_for_fill(&self.items, &self.links());
        let (under, over) = (under.into_iter().cloned().collect(), over.into_iter().cloned().collect());
        self.recolour_between(at, bitmap, under, over);
    }

    /// The same with the two parts of the items, as [`split_for_fill`] made them for the picture the bitmap comes from.
    pub fn recolour_between(&mut self, at: PtF, bitmap: Arc<Bitmap>, under: Vec<Item>, over: Vec<Item>) {
        self.push_undo();
        self.items = under;
        self.push_item(Kind::Recolour { at, bitmap }, self.color);
        self.items.extend(over);
        self.area = None;
        self.selected = None;
    }

    /// The area becomes a piece that can be dragged, with `fill` left behind: one step. Returns the piece's id.
    pub fn lift(&mut self, bitmap: Arc<Bitmap>, r: FRect, fill: Color) -> u32 {
        self.clear_area(r, fill);
        let id = self.push_item(Kind::piece((r.l, r.t), bitmap), self.color);
        self.selected = Some(id);
        id
    }

    /// The copied piece is put on top, a little aside of where it came from, selected and with the select tool so it can be dragged.
    pub fn paste(&mut self) -> bool {
        let Some((bitmap, copied)) = self.clip.clone() else { return false };
        self.finish_edit();
        let off = (16.0 * self.unit).round();
        let sel = self.sel_f();
        // (inside the snip; a piece larger than the snip keeps to its left and top)
        let x = (copied.at.0 + off).min(sel.r - copied.size.0 as f32).max(sel.l);
        let y = (copied.at.1 + off).min(sel.b - copied.size.1 as f32).max(sel.t);
        self.push_undo();
        let id = self.push_item(Kind::Piece { at: (x, y), size: copied.size, scale: copied.scale, shown: copied.shown, bitmap: bitmap.clone(), look: copied.look }, copied.color);
        // (the copy's own formatting, not what new pieces get)
        if let Some(it) = self.item_mut(id) {
            it.width = copied.width;
            if let Kind::Piece { look, .. } = &mut it.kind {
                *look = copied.look;
            }
        }
        self.clip = Some((bitmap, Copied { at: (x, y), ..copied }));
        self.area = None;
        self.tool = Tool::Select;
        self.selected = Some(id);
        true
    }

    /// The look of the selected piece, `None` when none is: what the strip at it shows.
    pub fn piece_shown(&self) -> Option<(u32, PieceLook)> {
        let it = self.item(self.selected?)?;
        match &it.kind {
            Kind::Piece { look, .. } => Some((it.id, *look)),
            _ => None,
        }
    }

    /// A choice in the strip: for the selected piece, and for the pieces inserted or lifted from now on.
    pub fn choose_piece(&mut self, choice: PieceChoice) {
        let Some((id, now)) = self.piece_shown() else { return };
        self.piece_look = self.piece_look.with(choice, self.unit);
        let then = now.with(choice, self.unit);
        if then == now {
            return;
        }
        self.step_for(id);
        let (color, width) = (self.color, STROKES[self.size.min(2)] * self.unit);
        if let Some(i) = self.item_mut(id) {
            if let Kind::Piece { look, .. } = &mut i.kind {
                *look = then;
            }
            // (a new border takes the colour and size the bar shows: choosing them left the borderless piece alone)
            if now.border.is_none() && then.border.is_some() {
                (i.color, i.width) = (color, width);
            }
        }
    }

    /// A picture from outside the snip is put on it around `middle`, selected and with the select tool, as one step. It keeps its
    /// size where that leaves a tenth of the snip free on every side, else it is shrunk into that room.
    pub fn insert(&mut self, bitmap: Arc<Bitmap>, middle: PtF) {
        self.finish_edit();
        let sel = self.sel_f();
        let (bw, bh) = (bitmap.w as f32, bitmap.h as f32);
        let scale = (sel.width() * 0.8 / bw).min(sel.height() * 0.8 / bh).min(1.0);
        let size = (((bw * scale).round() as u32).max(1), ((bh * scale).round() as u32).max(1));
        let (w, h) = (size.0 as f32, size.1 as f32);
        let inside = |x: f32, y: f32| ((x.round().min(sel.r - w)).max(sel.l), (y.round().min(sel.b - h)).max(sel.t));
        let mut at = inside(middle.0 - w / 2.0, middle.1 - h / 2.0);
        // (beside one that lies at the very same place: down and right, or back up where the snip ends)
        let taken = |at: PtF, items: &[Item]| items.iter().any(|i| matches!(i.kind, Kind::Piece { at: p, .. } if p == at));
        let mut step = (16.0 * self.unit).round();
        // (twice over the items: turning back at the snip's end passes the places already tried)
        for _ in 0..2 * self.items.len() + 2 {
            if !taken(at, &self.items) {
                break;
            }
            let next = inside(at.0 + step, at.1 + step);
            if next == at {
                step = -step;
            }
            at = inside(at.0 + step, at.1 + step);
        }
        self.push_undo();
        let shown = Shown::whole(&bitmap);
        let id = self.push_item(Kind::Piece { at, size, scale, shown, bitmap, look: self.piece_look }, self.color);
        self.area = None;
        self.tool = Tool::Select;
        self.selected = Some(id);
    }

    /// Escape: finishes typing, else deselects. True when it did something (false: the snip itself is cancelled).
    pub fn escape(&mut self) -> bool {
        if self.typing.is_some() {
            self.finish_edit();
            return true;
        }
        if self.draft.take().is_some() || self.fill_draft.take().is_some() || self.area.take().is_some() {
            return true;
        }
        if self.cropping().is_some() {
            self.crop = None;
            return true;
        }
        self.selected.take().is_some()
    }

    /// A colour was chosen: it becomes the colour of new items and of the selected one.
    pub fn set_color(&mut self, c: Color) {
        self.color = c;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| i.color != c && (!i.kind.covers() || matches!(i.kind, Kind::Lens { .. }) || i.kind.bordered()))
        {
            self.step_for(id);
            if let Some(i) = self.item_mut(id) {
                i.color = c;
            }
            self.censor_over_fills(id);
        }
    }

    /// A size was chosen: for new items and the selected one.
    pub fn set_size(&mut self, ix: usize) {
        self.size = ix.min(2);
        let Some(id) = self.selected else { return };
        let Some(tool) = self.item(id).filter(|i| i.kind.bordered() || !matches!(i.kind, Kind::Piece { .. } | Kind::Fill(_) | Kind::Recolour { .. })).map(|i| tool_of(&i.kind)) else { return };
        let saved = self.tool;
        self.tool = tool;
        let w = self.new_width();
        self.tool = saved;
        if self.item(id).is_some_and(|i| (i.width - w).abs() > f32::EPSILON) {
            self.step_for(id);
            let typing = self.editing() == Some(id);
            if let Some(i) = self.item_mut(id) {
                i.width = w;
                i.relayout(typing);
            }
            self.censor_over_fills(id);
        }
    }

    /// The choices of the line options: the selected line's, else what the tool draws next; `None` where there are no lines.
    pub fn line_look(&self) -> Option<Look> {
        match self.selected.and_then(|id| self.item(id)).map(|i| &i.kind) {
            Some(Kind::Arrow(s) | Kind::Line(s)) => Some(s.look),
            _ => Some(self.looks[look_ix(self.tool)?]),
        }
    }

    /// A line option was chosen: for the selected line, and for the lines drawn with the same tool from now on.
    pub fn choose_line(&mut self, choice: Choice) {
        let line = self.selected.and_then(|id| self.item(id)).filter(|i| matches!(i.kind, Kind::Arrow(_) | Kind::Line(_)));
        let (id, tool) = (line.map(|i| i.id), line.map_or(self.tool, |i| tool_of(&i.kind)));
        let Some(ix) = look_ix(tool) else { return };
        let Some(now) = self.line_look() else { return };
        self.looks[ix] = self.looks[ix].with(choice);
        if let Some(id) = id
            && !now.has(choice)
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Arrow(s) | Kind::Line(s), .. }) = self.item_mut(id) {
                s.look = now.with(choice);
            }
        }
    }

    /// The selected line with a text: its id, what is chosen for the text and where it stands. The strip at the text shows this.
    pub fn label_shown(&self) -> Option<(u32, LabelLook, Placed)> {
        let it = self.item(self.selected?)?;
        let (Kind::Arrow(s) | Kind::Line(s)) = &it.kind else { return None };
        s.label.has_text().then(|| (it.id, s.label.look, s.place_label(it.width)))
    }

    /// A choice for a line's text: for the selected one, and for the lines drawn with the same tool from now on. (A place that a
    /// drag set is not a choice and does not pass on.)
    pub fn choose_label(&mut self, choice: LabelChoice) {
        let Some((id, look, _)) = self.label_shown() else { return };
        let Some(ix) = self.item(id).and_then(|i| look_ix(tool_of(&i.kind))) else { return };
        if !matches!(choice, LabelChoice::Place(Place::At(_))) {
            self.label_looks[ix] = self.label_looks[ix].with(choice);
        }
        let now = look.with(choice);
        if now == look {
            return;
        }
        self.step_for(id);
        let unit = self.unit;
        if let Some(i) = self.item_mut(id) {
            if let Kind::Arrow(s) | Kind::Line(s) = &mut i.kind {
                (s.label.look, s.label.em) = (now, now.size.em(unit));
            }
            i.relayout(false);
        }
    }

    /// A line's text was dragged to this place along it. The history step is the drag's, and the place stays this line's own.
    pub fn move_label(&mut self, id: u32, place: Place) {
        if let Some(Item { kind: Kind::Arrow(s) | Kind::Line(s), .. }) = self.item_mut(id) {
            s.label.look.place = place;
        }
    }

    /// What a double click at `p` types into: the line that is hit on top (with the Select, Arrow or Line tool), else what
    /// [`Doc::box_at`] finds.
    pub fn type_target(&self, p: PtF) -> Option<u32> {
        let tol = self.tolerance();
        if matches!(self.tool, Tool::Select | Tool::Arrow | Tool::Line)
            && let Some((ix, i)) = self.items.iter().enumerate().rev().find(|(_, i)| i.hit(p, tol))
            && matches!(i.kind, Kind::Arrow(_) | Kind::Line(_))
        {
            return (!self.filled_over(ix)).then_some(i.id);
        }
        self.box_at(p)
    }

    /// The selected rectangle, ellipse or shape.
    fn selected_box(&self) -> Option<&Boxed> {
        match &self.item(self.selected?)?.kind {
            Kind::Boxed(b) => Some(b),
            _ => None,
        }
    }

    /// The choices of the options: the selected drawing's, else what the tool draws next; `None` where there are none.
    pub fn box_look(&self) -> Option<BoxLook> {
        match self.selected_box() {
            Some(b) => Some(b.look),
            None => box_ix(self.tool).map(|i| self.box_looks[i]),
        }
    }

    /// Whether the options have corners to offer: only a rectangle's outline has them.
    pub fn corners_offered(&self) -> bool {
        match self.selected_box() {
            Some(b) => b.form == Form::Rect,
            None => self.tool == Tool::Rect,
        }
    }

    /// An option was chosen: for the selected drawing, and for what the tool that drew it draws from now on (a shape's corners are
    /// its own).
    pub fn choose_box(&mut self, choice: BoxChoice) {
        if self.box_look().is_none() {
            return;
        }
        let corners = matches!(choice, BoxChoice::Corners(_));
        if corners && !self.corners_offered() {
            return;
        }
        let tool = self.selected_box().map_or(self.tool, |b| b.tool);
        if let Some(i) = box_ix(tool)
            && !(corners && tool == Tool::Shape)
        {
            self.box_looks[i] = self.box_looks[i].with(choice, self.unit);
        }
        let Some(id) = self.selected else { return };
        let Some(b) = self.selected_box() else { return };
        let look = b.look.with(choice, self.unit);
        if look == b.look {
            return;
        }
        self.step_for(id);
        let (typing, unit) = (self.editing() == Some(id), self.unit);
        if let Some(i) = self.item_mut(id) {
            if let Kind::Boxed(b) = &mut i.kind {
                (b.look, b.em) = (look, look.size.em(unit));
            }
            i.relayout(typing);
        }
    }

    /// What a double click types into with the current tool: the Select tool opens any, the Rectangle tool its rectangles, the
    /// Ellipse and Shapes tools ellipses and shapes.
    fn types_into(&self, b: &Boxed) -> bool {
        match self.tool {
            Tool::Select => true,
            Tool::Rect => b.tool == Tool::Rect,
            Tool::Ellipse | Tool::Shape => b.tool != Tool::Rect,
            _ => false,
        }
    }

    /// The drawing a double click at `p` types into: the one that is hit on top, or, where nothing is hit, the topmost around `p`.
    pub fn box_at(&self, p: PtF) -> Option<u32> {
        let tol = self.tolerance();
        let open = |(ix, i): (usize, &Item)| (matches!(&i.kind, Kind::Boxed(b) if self.types_into(b)) && !self.filled_over(ix)).then_some(i.id);
        match self.items.iter().enumerate().rev().find(|(_, i)| i.hit(p, tol)) {
            Some(hit) => open(hit),
            None => self.items.iter().enumerate().rev().filter(|(_, i)| matches!(&i.kind, Kind::Boxed(b) if b.in_body(p))).find_map(open),
        }
    }

    /// Moves the selected drawing in the order, as one step.
    pub fn reorder(&mut self, to: Layer) {
        let Some(id) = self.selected.filter(|_| self.selected_box().is_some()) else { return };
        let Some(items) = reordered(&self.items, id, to) else { return };
        self.step_for(id);
        self.items = items;
    }

    pub fn set_censor_mode(&mut self, m: CensorMode) {
        self.censor = m;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Censor { mode, .. } if mode != m))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Censor { mode, .. }, .. }) = self.item_mut(id) {
                *mode = m;
            }
            self.censor_over_fills(id);
        }
    }

    pub fn set_connect_steps(&mut self, on: bool) {
        self.connect_steps = on;
    }

    pub fn toggle_connect_steps(&mut self) {
        self.connect_steps = !self.connect_steps;
    }

    // ---- the text being typed

    /// The item being typed into.
    pub fn editing(&self) -> Option<u32> {
        self.typing.as_ref().map(|t| t.id)
    }

    /// The open text's caret, selection and history.
    pub fn editor(&self) -> Option<&Editor> {
        self.typing.as_ref().map(|t| &t.editor)
    }

    /// A history step for a change of the item `id`, unless it is the one being typed: its session is a step already.
    pub fn step_for(&mut self, id: u32) {
        if self.editing() != Some(id) {
            self.push_undo();
        }
    }

    /// A text item is made at `at` and typed into. It wraps at the snip's right edge as it is now; started so close to that edge
    /// that there is not room for four letters' height, it starts further left.
    pub fn begin_text(&mut self, at: PtF) -> u32 {
        self.finish_edit();
        self.push_undo();
        let mut item = self.make_item(Kind::text(at, "", 0.0));
        let (id, em) = (item.id, item.width);
        let (sel, pad) = (self.sel_f(), em * BACKGROUND_PAD);
        if let Kind::Text { at, width, .. } = &mut item.kind {
            let room = em * 4.0;
            if sel.r - at.0 - pad < room {
                at.0 = (sel.r - room - pad).max(sel.l);
            }
            *width = (sel.r - at.0 - pad).max(em);
        }
        item.relayout(true);
        self.items.push(item);
        self.typings += 1;
        self.typing = Some(Typing { id, editor: Editor::new("", false), fresh: true, goal: None, session: self.typings });
        self.selected = Some(id);
        id
    }

    /// An existing text or numbered marker label is typed into again.
    pub fn edit_text(&mut self, id: u32) {
        if self.editing() == Some(id) {
            return;
        }
        self.finish_edit();
        let editor = match self.item(id).map(|i| &i.kind) {
            Some(Kind::Text { text, .. }) => Editor::new(text, false),
            Some(Kind::Number { label, .. }) => Editor::new(label, true),
            Some(Kind::Boxed(b)) => Editor::new(&b.text, false),
            Some(Kind::Arrow(s) | Kind::Line(s)) => Editor::new(&s.label.text, false),
            _ => return,
        };
        self.push_undo();
        self.typings += 1;
        self.typing = Some(Typing { id, editor, fresh: false, goal: None, session: self.typings });
        self.selected = Some(id);
        if let Some(i) = self.item_mut(id) {
            i.relayout(true);
        }
    }

    /// Does `f` to the open text and shows what came of it in the item. False when nothing is open or `f` did nothing.
    pub fn edit(&mut self, f: impl FnOnce(&mut Editor) -> bool) -> bool {
        let Some(t) = self.typing.as_mut() else { return false };
        t.goal = None;
        if !f(&mut t.editor) {
            return false;
        }
        let (id, now) = (t.id, t.editor.text().to_string());
        let Some(i) = self.item_mut(id) else { return false };
        match &mut i.kind {
            Kind::Text { text, .. } => *text = now,
            Kind::Number { label, .. } => *label = now,
            Kind::Boxed(b) => b.text = now,
            Kind::Arrow(s) | Kind::Line(s) => s.label.text = now,
            _ => return false,
        }
        i.relayout(true);
        true
    }

    /// Moves the caret or the selection.
    pub fn move_caret(&mut self, f: impl FnOnce(&mut Editor)) -> bool {
        let Some(t) = self.typing.as_mut() else { return false };
        t.goal = None;
        f(&mut t.editor);
        true
    }

    /// Whether the text or label being typed takes markdown; `Some(true)`: headers and bullets too (a text, not a label).
    pub fn styles_offered(&self) -> Option<bool> {
        match self.item(self.editing()?)?.kind {
            Kind::Text { md: true, .. } => Some(true),
            Kind::Number { md: true, .. } => Some(false),
            Kind::Boxed(ref b) if b.md => Some(true),
            Kind::Arrow(ref s) | Kind::Line(ref s) if s.label.md => Some(true),
            _ => None,
        }
    }

    /// Whether pressing the button would take its style away.
    pub fn style_lit(&self, button: Button) -> bool {
        let (Some(blocks), Some(e)) = (self.styles_offered(), self.editor()) else { return false };
        let sel = e.selection();
        let (anchor, caret) = if e.caret() == sel.start { (sel.end, sel.start) } else { (sel.start, sel.end) };
        match button {
            Button::Mark(m) => markup::has_mark(e.text(), anchor, caret, m, blocks),
            Button::Block(k) => blocks && markup::has_block(e.text(), anchor, caret, k),
        }
    }

    /// A style shortcut or button: one step of the typing's history.
    pub fn style(&mut self, button: Button) -> bool {
        let Some(blocks) = self.styles_offered() else { return false };
        if matches!(button, Button::Block(_)) && !blocks {
            return false;
        }
        self.edit(|e| {
            let sel = e.selection();
            let (anchor, caret) = if e.caret() == sel.start { (sel.end, sel.start) } else { (sel.start, sel.end) };
            let change = match button {
                Button::Mark(m) => markup::toggle_mark(e.text(), anchor, caret, m, blocks),
                Button::Block(k) => markup::toggle_block(e.text(), anchor, caret, k),
            };
            let changed = change.text != e.text();
            if changed {
                e.replace(change.text, change.anchor, change.caret);
            }
            changed
        })
    }

    /// The open typing's number and whether it takes one line only.
    pub fn typing_session(&self) -> Option<(u32, bool)> {
        self.typing.as_ref().map(|t| (t.session, t.editor.single_line()))
    }

    /// Inserts `text` if the typing with number `session` is still open.
    pub fn paste_into(&mut self, session: u32, text: &str) -> bool {
        self.typing.as_ref().is_some_and(|t| t.session == session) && self.edit(|e| e.paste(text))
    }

    /// The open item's layout, which the caret moves over.
    fn open_layout(&self) -> Option<Arc<Layout>> {
        match &self.item(self.editing()?)?.kind {
            Kind::Text { layout, .. } | Kind::Number { layout, .. } => Some(layout.clone()),
            Kind::Boxed(b) => Some(b.layout.clone()),
            Kind::Arrow(s) | Kind::Line(s) => Some(s.label.layout.clone()),
            _ => None,
        }
    }

    /// A caret key: by character, word or to an end in the source; up, down, Home and End on the lines as they are shown.
    pub fn caret_to(&mut self, to: Move, extend: bool) -> bool {
        let Some(layout) = self.open_layout() else { return false };
        let Some(t) = self.typing.as_mut() else { return false };
        let goal = t.goal.take();
        let e = &mut t.editor;
        match to {
            Move::Left => e.left(false, extend),
            Move::Right => e.right(false, extend),
            Move::WordLeft => e.left(true, extend),
            Move::WordRight => e.right(true, extend),
            Move::TextStart => e.caret_to_start(extend),
            Move::TextEnd => e.caret_to_end(extend),
            Move::LineStart => e.set_caret(layout.row_start(e.caret()), extend),
            Move::LineEnd => e.set_caret(layout.row_end(e.caret()), extend),
            Move::Up | Move::Down => {
                let (pos, x) = layout.vertical(e.caret(), to == Move::Down, goal);
                e.set_caret(pos, extend);
                t.goal = Some(x);
            }
        }
        true
    }

    pub fn type_text(&mut self, s: &str) -> bool {
        self.edit(|e| e.type_text(s))
    }

    pub fn backspace(&mut self) -> bool {
        self.edit(|e| e.delete_back(false))
    }

    /// Ends the typing. A text with nothing in it is dropped (with the history step of its making, when it was made by this edit).
    /// A numbered marker is never dropped when its label is cleared.
    pub fn finish_edit(&mut self) {
        let Some(Typing { id, fresh, .. }) = self.typing.take() else { return };
        if let Some(i) = self.item_mut(id) {
            if let Kind::Number { label, .. } = &mut i.kind
                && label.trim().is_empty()
            {
                label.clear();
            }
            // (a rectangle stays; blanks left in it are no text, and no step)
            if let Kind::Boxed(b) = &mut i.kind
                && b.text.trim().is_empty()
            {
                b.text.clear();
            }
            if let Kind::Arrow(s) | Kind::Line(s) = &mut i.kind
                && !s.label.has_text()
            {
                s.label.text.clear();
            }
            i.relayout(false);
        }
        if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Number { .. } | Kind::Boxed(_) | Kind::Arrow(_) | Kind::Line(_))) {
            self.drop_unchanged_step(id);
            return;
        }
        let empty = matches!(self.item(id).map(|i| &i.kind), Some(Kind::Text { text, .. }) if text.trim().is_empty());
        if empty {
            self.items.retain(|i| i.id != id);
            if self.selected == Some(id) {
                self.selected = None;
            }
            // (a new text that stayed empty leaves no step; an old one that was emptied can be brought back)
            if fresh {
                self.undo.pop();
            }
        } else if !fresh {
            self.drop_unchanged_step(id);
        }
    }

    /// An edit that changed nothing is not a step.
    fn drop_unchanged_step(&mut self, id: u32) {
        if let (Some(snap), Some(now)) = (self.undo.last(), self.item(id))
            && snap.items.iter().find(|i| i.id == id) == Some(now)
        {
            self.undo.pop();
        }
    }
}

/// A new line's text: none yet, looking as the tool's last choices.
fn new_label(look: LabelLook, md: bool, unit: f32) -> Label {
    Label { look, md, em: look.size.em(unit), ..Label::default() }
}

/// Where [`Doc`] keeps the tool's line options.
fn look_ix(tool: Tool) -> Option<usize> {
    match tool {
        Tool::Arrow => Some(0),
        Tool::Line => Some(1),
        _ => None,
    }
}

/// Where [`Doc`] keeps the tool's options of rectangles, ellipses and shapes.
fn box_ix(tool: Tool) -> Option<usize> {
    match tool {
        Tool::Rect => Some(0),
        Tool::Ellipse => Some(1),
        Tool::Shape => Some(2),
        _ => None,
    }
}

/// The tool whose items are of this kind (a size change picks the width by it).
pub fn tool_of(k: &Kind) -> Tool {
    match k {
        Kind::Arrow(_) => Tool::Arrow,
        Kind::Line(_) => Tool::Line,
        Kind::Boxed(b) => b.tool,
        Kind::Text { .. } => Tool::Text,
        Kind::Pencil(_) => Tool::Pencil,
        Kind::Marker(_) => Tool::Marker,
        Kind::Number { .. } => Tool::Number,
        Kind::Censor { .. } => Tool::Censor,
        Kind::Spotlight(_) => Tool::Spotlight,
        Kind::Piece { .. } | Kind::Fill(_) => Tool::Area,
        Kind::Erase(_) => Tool::Eraser,
        Kind::Lens { .. } => Tool::Lens,
        Kind::Recolour { .. } => Tool::Fill,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::boxed::Pattern;

    fn doc() -> Doc {
        Doc::new(Rect::new(100, 100, 500, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0))
    }

    fn rect_item(d: &mut Doc, r: FRect) -> u32 {
        d.tool = Tool::Rect;
        let it = d.new_item(Kind::rect(r));
        d.add(it)
    }

    #[test]
    fn the_tool_letters_are_the_ones_of_the_brief_and_unique() {
        let letters: String = Tool::ALL.iter().map(|t| t.letter()).collect();
        assert_eq!(letters, "SXALROUTPMNBGEFHCI");
        for t in Tool::ALL {
            assert_eq!(Tool::of_letter(t.letter().to_ascii_lowercase()), Some(t));
        }
        assert_eq!(Tool::of_letter('q'), None);
    }

    #[test]
    fn a_fill_lies_over_the_picture_and_under_the_drawings() {
        let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
        d.tool = Tool::Line;
        let line = d.new_item(Kind::line((10.0, 10.0), (60.0, 10.0)));
        let line = d.add(line);
        d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
        let order = paint_order(&d.items);
        assert!(matches!(order[0].kind, Kind::Recolour { .. }));
        assert_eq!(order[1].id, line);
        assert_eq!(d.top_hit((30.0, 10.0)), Some(line), "the drawing is still picked up");
        assert_eq!(d.top_hit((30.0, 50.0)), None, "a fill is not");
        assert_eq!(split_for_fill(&d.items, &[]).0.len(), 1);
        assert!(order[0].kind.hides() && !order[0].kind.covers());
        d.undo();
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn a_censor_moved_after_a_fill_goes_over_it_and_a_piece_under_a_fill_is_left_alone() {
        let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
        d.tool = Tool::Censor;
        let censor = d.new_item(Kind::Censor { r: FRect { l: 10.0, t: 10.0, r: 30.0, b: 30.0 }, mode: CensorMode::Solid });
        let censor = d.add(censor);
        let piece = d.new_item(Kind::piece((60.0, 60.0), Bitmap::new(10, 10, vec![255; 400])));
        let piece = d.add(piece);
        assert_eq!(d.top_hit((65.0, 65.0)), Some(piece));
        d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
        assert_eq!(d.top_hit((65.0, 65.0)), None, "the piece is part of the filled picture now");
        let moved = d.item(censor).unwrap().moved((40.0, 0.0));
        d.replace_item(censor, moved);
        assert_eq!(paint_order(&d.items).last().unwrap().id, censor);
    }

    #[test]
    fn a_censor_changed_after_a_fill_goes_over_it() {
        type Change = fn(&mut Doc);
        let changes: [(&str, Change); 3] = [
            ("mode", |d| d.set_censor_mode(CensorMode::Solid)),
            ("size", |d| d.set_size(2)),
            ("colour", |d| d.set_color(Color(9, 9, 9))),
        ];
        for (what, change) in changes {
            let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
            d.tool = Tool::Censor;
            let censor = d.new_item(Kind::Censor { r: FRect { l: 10.0, t: 10.0, r: 30.0, b: 30.0 }, mode: CensorMode::Pixelate });
            let censor = d.add(censor);
            d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
            d.selected = Some(censor);
            // (what is chosen already changes nothing, so nothing moves)
            d.set_censor_mode(CensorMode::Pixelate);
            d.set_size(1);
            d.set_color(Color(1, 2, 3));
            assert_eq!(d.items[0].id, censor, "{what}: still under the fill");
            change(&mut d);
            assert_eq!(paint_order(&d.items).last().unwrap().id, censor, "{what}");
            d.undo();
            assert_eq!(d.items[0].id, censor, "{what}: one step back, under the fill again");
        }
    }

    #[test]
    fn a_redone_fill_lets_go_of_a_piece_it_covers_and_keeps_hold_of_a_glass() {
        for (kind, held) in [(Kind::piece((60.0, 60.0), Bitmap::new(10, 10, vec![255; 400])), false), (Kind::Lens { at: (60.0, 60.0) }, true)] {
            let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
            let under = d.new_item(kind);
            let under = d.add(under);
            d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
            d.undo();
            d.selected = Some(under);
            d.redo();
            assert_eq!(d.selected, held.then_some(under));
        }
    }

    #[test]
    fn a_fill_holds_what_a_later_cover_touches_and_lifts_the_rest() {
        // (each item, a stroke that only comes near it, and one that touches what it paints)
        let box_ = FRect { l: 20.0, t: 20.0, r: 80.0, b: 80.0 };
        let hook = vec![(20.0, 20.0), (80.0, 20.0), (80.0, 80.0)];
        let cases = [
            (Kind::rect(box_), (50.0, 50.0), (80.0, 50.0)),
            (Kind::ellipse(box_), (22.0, 22.0), (50.0, 20.0)),
            (Kind::line((20.0, 20.0), (80.0, 80.0)), (70.0, 30.0), (50.0, 50.0)),
            (Kind::arrow((20.0, 50.0), (80.0, 50.0)), (50.0, 65.0), (64.0, 59.0)),
            // (drawn rounded: it stays away from its corner)
            (Kind::Pencil(hook.clone()), (82.0, 14.0), (72.0, 28.0)),
            (Kind::Marker(hook), (30.0, 60.0), (30.0, 30.0)),
            (Kind::text((20.0, 20.0), "a", 1000.0), (50.0, 60.0), (82.0, 30.0)),
            (Kind::Lens { at: (50.0, 50.0) }, (70.0, 50.0), (53.0, 50.0)),
        ];
        for (kind, near, on) in cases {
            for (at, held) in [(near, false), (on, true)] {
                let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
                let mut it = d.new_item(kind.clone());
                it.width = 4.0;
                // (a text of 60 x 20, whatever the font measures)
                if let Kind::Text { layout, .. } = &mut it.kind {
                    *layout = Arc::new(Layout { width: 60.0, height: 20.0, rows: Vec::new() });
                }
                let id = d.add(it);
                let mut rub = d.new_item(Kind::Erase(vec![at]));
                rub.width = 4.0;
                d.add(rub);
                d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
                let ix = d.items.iter().position(|i| i.id == id).unwrap();
                assert_eq!(d.filled_over(ix), held, "{kind:?} and {at:?}");
            }
        }
    }

    #[test]
    fn a_censor_made_inside_a_spotlight_is_picked_up_after_a_fill_too() {
        let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
        let spot = d.new_item(Kind::Spotlight(FRect { l: 10.0, t: 10.0, r: 90.0, b: 90.0 }));
        let spot = d.add(spot);
        let censor = d.new_item(Kind::Censor { r: FRect { l: 30.0, t: 30.0, r: 50.0, b: 50.0 }, mode: CensorMode::Solid });
        let censor = d.add(censor);
        for _ in 0..2 {
            assert_eq!((d.top_hit((40.0, 40.0)), d.top_hit((80.0, 80.0))), (Some(censor), Some(spot)));
            d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
        }
    }

    #[test]
    fn a_censor_under_a_later_piece_or_stroke_is_not_picked_up_through_a_spotlight() {
        for cover in [Kind::piece((30.0, 30.0), Bitmap::new(20, 20, vec![255; 1600])), Kind::Erase(vec![(40.0, 40.0)])] {
            let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
            for kind in [Kind::Spotlight(FRect { l: 10.0, t: 10.0, r: 90.0, b: 90.0 }), Kind::Censor { r: FRect { l: 30.0, t: 30.0, r: 50.0, b: 50.0 }, mode: CensorMode::Solid }, cover] {
                let it = d.new_item(kind);
                d.add(it);
            }
            d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
            assert_eq!(d.top_hit((40.0, 40.0)), None, "the cover is part of the filled picture, and so is what lies under it");
        }
    }

    #[test]
    fn a_drawing_under_one_that_stays_below_a_fill_stays_below_it_too() {
        let mut d = Doc::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0, Color(1, 2, 3));
        d.tool = Tool::Line;
        let mut ids = Vec::new();
        for kind in [Kind::line((10.0, 10.0), (10.0, 50.0)), Kind::line((5.0, 30.0), (90.0, 30.0)), Kind::line((5.0, 80.0), (90.0, 80.0)), Kind::Erase(vec![(80.0, 30.0)])] {
            let it = d.new_item(kind);
            ids.push(d.add(it));
        }
        d.recolour((0.0, 0.0), Bitmap::new(100, 100, vec![255; 40_000]));
        let fill = ids[3] + 1;
        assert_eq!(paint_order(&d.items).iter().map(|i| i.id).collect::<Vec<_>>(), [ids[0], ids[1], ids[3], fill, ids[2]]);
    }

    #[test]
    fn undo_and_redo_walk_the_history_and_a_new_change_ends_the_redo() {
        let mut d = doc();
        let a = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        let b = rect_item(&mut d, FRect { l: 210., t: 110., r: 300., b: 200. });
        assert_eq!(d.items.len(), 2);
        assert!(d.undo());
        assert_eq!(d.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a]);
        assert!(d.can_redo());
        assert!(d.redo());
        assert_eq!(d.items.last().map(|i| i.id), Some(b));
        d.undo();
        let c = rect_item(&mut d, FRect { l: 120., t: 300., r: 160., b: 340. });
        assert!(!d.can_redo(), "a new change ends the redo");
        assert_eq!(d.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a, c]);
        let mut empty = doc();
        assert!(!empty.undo() && !empty.redo());
    }

    #[test]
    fn the_history_is_bounded() {
        let mut d = doc();
        for i in 0..(HISTORY + 20) {
            rect_item(&mut d, FRect { l: 110. + i as f32, t: 110., r: 200., b: 200. });
        }
        let mut steps = 0;
        while d.undo() {
            steps += 1;
        }
        assert_eq!(steps, HISTORY);
    }

    #[test]
    fn the_topmost_item_is_the_one_hit_and_a_rectangle_is_picked_by_its_border() {
        let mut d = doc();
        let big = rect_item(&mut d, FRect { l: 110., t: 110., r: 400., b: 390. });
        let small = rect_item(&mut d, FRect { l: 200., t: 200., r: 300., b: 300. });
        assert_eq!(d.top_hit((200., 250.)), Some(small), "on the small one's border");
        assert_eq!(d.top_hit((110., 250.)), Some(big), "on the big one's border");
        assert_eq!(d.top_hit((250., 250.)), None, "the inside of an outline is not the item");
        assert_eq!(d.top_hit((450., 250.)), None);
    }

    #[test]
    fn a_line_is_hit_near_it_and_not_beyond_its_ends() {
        let mut d = doc();
        d.tool = Tool::Line;
        let it = d.new_item(Kind::line((150., 150.), (350., 150.)));
        let id = d.add(it);
        assert_eq!(d.top_hit((250., 153.)), Some(id));
        assert_eq!(d.top_hit((250., 170.)), None);
        assert_eq!(d.top_hit((380., 150.)), None);
    }

    #[test]
    fn a_numbered_marker_counts_on_from_the_highest_even_after_a_delete() {
        let mut d = doc();
        d.tool = Tool::Number;
        for k in 1..=3 {
            assert_eq!(d.next_number(), k);
            let it = d.new_item(Kind::number((150. + 40. * k as f32, 150.), k, None));
            d.add(it);
        }
        d.selected = Some(d.items[1].id);
        assert!(d.delete_selected());
        assert_eq!(d.next_number(), 4, "the gap is not filled: the numbers already on the picture keep their meaning");
        d.undo();
        assert_eq!(d.items.len(), 3);
    }

    #[test]
    fn shift_keeps_a_line_on_a_45_degree_step_and_a_box_square() {
        let p = constrain_line((0., 0.), (100., 12.));
        assert!(p.1.abs() < 1e-3, "exactly horizontal: {p:?}");
        let q = constrain_line((10., 10.), (60., 70.));
        assert!(((q.0 - 10.) - (q.1 - 10.)).abs() < 1e-3, "{q:?}: on the diagonal");
        let len = ((60f32 - 10.).powi(2) + (70f32 - 10.).powi(2)).sqrt();
        let got = ((q.0 - 10.).powi(2) + (q.1 - 10.).powi(2)).sqrt();
        assert!((len - got).abs() < 0.01, "the length is kept");
        assert_eq!(constrain_square((10., 10.), (50., 25.)), (50., 50.));
        assert_eq!(constrain_square((10., 10.), (-20., 25.)), (-20., 40.), "the direction of each side is kept");
    }

    #[test]
    fn a_handle_drags_its_side_or_corner_and_flips_when_it_crosses() {
        let r = FRect { l: 100., t: 100., r: 200., b: 200. };
        assert_eq!(resize_rect(r, Handle::E, (260., 50.), false), FRect { l: 100., t: 100., r: 260., b: 200. });
        assert_eq!(resize_rect(r, Handle::NW, (120., 130.), false), FRect { l: 120., t: 130., r: 200., b: 200. });
        let flipped = resize_rect(r, Handle::W, (260., 0.), false);
        assert_eq!((flipped.l, flipped.r), (200., 260.));
        let sq = resize_rect(r, Handle::SE, (300., 250.), true);
        assert_eq!((sq.width(), sq.height()), (200., 200.), "square: the longer side wins");
        assert_eq!((sq.l, sq.t), (100., 100.), "and the opposite corner stays");
    }

    #[test]
    fn spotlight_holes_leave_pieces_that_cover_exactly_the_rest() {
        let outer = FRect { l: 0., t: 0., r: 100., b: 100. };
        let holes = [FRect { l: 10., t: 10., r: 40., b: 40. }, FRect { l: 30., t: 30., r: 60., b: 60. }];
        let pieces = subtract_rects(outer, &holes);
        let area: f32 = pieces.iter().map(|p| p.width() * p.height()).sum();
        // the union of the holes is 900 + 900 - 100 = 1700
        assert!((area - (10000. - 1700.)).abs() < 0.01, "area {area}");
        for p in &pieces {
            for h in &holes {
                assert!(p.intersect(h).is_none(), "{p:?} must not overlap {h:?}");
            }
        }
        assert_eq!(subtract_rects(outer, &[]), vec![outer]);
    }

    #[test]
    fn text_is_typed_dropped_when_empty_and_edited_again_as_one_step() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        assert!(d.type_text("hi"));
        d.type_text("\u{1}x\n");
        d.type_text("yo");
        assert!(d.backspace());
        d.finish_edit();
        let Kind::Text { text, layout, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(text, "hix\ny");
        assert!(layout.height > 2.0 * d.item(id).unwrap().width, "two lines tall");
        // one step to undo for the whole typing
        assert!(d.undo());
        assert!(d.item(id).is_none());
        d.redo();
        // an empty text leaves nothing, and no step
        let before = d.can_undo();
        let id2 = d.begin_text((200., 200.));
        d.finish_edit();
        assert!(d.item(id2).is_none());
        assert_eq!(d.can_undo(), before);
        // editing again is one more step, and an edit that changes nothing is none
        d.edit_text(id);
        d.type_text("!");
        d.finish_edit();
        assert!(d.undo());
        let Kind::Text { text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(text, "hix\ny");
        d.redo();
        d.edit_text(id);
        let steps = d.undo.len();
        d.finish_edit();
        assert_eq!(d.undo.len(), steps - 1, "no change, no step");
    }

    #[test]
    fn colour_and_size_apply_to_the_selected_item_as_one_step_each() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        d.selected = Some(id);
        d.set_color(Color(0, 0, 255));
        assert_eq!(d.item(id).unwrap().color, Color(0, 0, 255));
        d.set_size(2);
        assert_eq!(d.item(id).unwrap().width, STROKES[2]);
        d.undo();
        assert_eq!(d.item(id).unwrap().width, STROKES[1]);
        d.undo();
        assert_eq!(d.item(id).unwrap().color, Color(255, 0, 0));
        // the same colour again is no step
        let steps = d.undo.len();
        d.set_color(Color(255, 0, 0));
        assert_eq!(d.undo.len(), steps);
    }

    #[test]
    fn a_colour_or_size_changed_while_typing_is_part_of_the_sessions_one_step() {
        let mut d = doc();
        d.tool = Tool::Text;
        let before = d.undo_depth();
        let id = d.begin_text((150., 150.));
        d.set_color(Color(1, 2, 3));
        d.set_size(2);
        d.finish_edit();
        assert!(d.item(id).is_none(), "nothing was typed");
        assert_eq!(d.undo_depth(), before, "and no step is left behind");
        let id = d.begin_text((150., 150.));
        d.type_text("a");
        d.set_color(Color(4, 5, 6));
        d.finish_edit();
        assert_eq!(d.undo_depth(), before + 1);
        assert!(d.undo());
        assert!(d.item(id).is_none());
    }

    #[test]
    fn undo_while_typing_goes_back_in_the_text_and_keeps_it_open() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        d.type_text("abc");
        d.edit(|e| e.paste("def"));
        assert!(d.undo());
        let Kind::Text { text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!((text.as_str(), d.editing()), ("abc", Some(id)));
        assert!(d.undo());
        assert!(!d.can_undo() && !d.undo(), "nothing left, and no other drawing is touched");
        assert_eq!(d.editing(), Some(id));
    }

    #[test]
    fn an_old_text_that_was_emptied_comes_back_with_undo() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        d.type_text("keep");
        d.finish_edit();
        d.edit_text(id);
        d.edit(|e| {
            e.select_all();
            e.delete_back(false)
        });
        d.finish_edit();
        assert!(d.item(id).is_none());
        assert!(d.undo());
        assert!(d.item(id).is_some());
    }

    fn rows_of(d: &Doc, id: u32) -> Vec<String> {
        let Kind::Text { layout, .. } = &d.item(id).unwrap().kind else { panic!() };
        layout.rows.iter().map(|r| r.runs.iter().map(|r| r.text.as_str()).collect()).collect()
    }

    #[test]
    fn a_long_text_wraps_at_the_snips_edge_and_moving_it_does_not_rewrap() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((150., 120.));
        d.edit(|e| e.paste("one two three four five six seven eight nine ten eleven twelve"));
        d.finish_edit();
        let rows = rows_of(&d, id);
        assert!(rows.len() > 1, "{rows:?}");
        let it = d.item(id).unwrap().clone();
        assert!(it.bounds().r <= d.sel_f().r, "nothing goes past the edge");
        d.replace_item(id, it.moved((-40., 10.)));
        d.edit_text(id);
        d.finish_edit();
        assert_eq!(rows_of(&d, id), rows);
    }

    #[test]
    fn a_text_started_close_to_the_right_edge_starts_further_left() {
        let mut d = doc();
        d.tool = Tool::Text;
        let right = d.sel_f().r;
        let id = d.begin_text((right - 5., 150.));
        d.type_text("ab");
        d.finish_edit();
        let it = d.item(id).unwrap();
        let Kind::Text { at, width, .. } = &it.kind else { panic!() };
        assert!((right - at.0 - it.width * (4.0 + BACKGROUND_PAD)).abs() < 0.01, "{at:?}");
        assert!((*width - it.width * 4.0).abs() < 0.01);
    }

    /// Run with `cargo test --release layout_of_a_full_paste -- --ignored`.
    #[test]
    #[ignore = "a timing: only meaningful in a release build"]
    fn layout_of_a_full_paste_is_fast() {
        let text: String = "Rechtsschutzversicherung and a few short words, then more of them. ".chars().cycle().take(10_000).collect();
        let started = std::time::Instant::now();
        for _ in 0..5 {
            assert!(!lay_out(&text, 22.0, Some(900.0), true, true, true).rows.is_empty());
        }
        let each = started.elapsed() / 5;
        assert!(each.as_millis() < 16, "{each:?}");
    }

    #[test]
    fn the_caret_moves_over_the_shown_lines_and_keeps_its_place_down_a_short_one() {
        let mut d = doc();
        d.tool = Tool::Text;
        d.begin_text((110., 110.));
        d.edit(|e| e.paste("abcdef\nx\nabcdef"));
        d.caret_to(Move::TextStart, false);
        for _ in 0..5 {
            d.caret_to(Move::Right, false);
        }
        d.caret_to(Move::Down, false);
        assert_eq!(d.editor().unwrap().caret(), 8, "the end of the short line");
        d.caret_to(Move::Down, false);
        assert_eq!(d.editor().unwrap().caret(), 14, "back where it was");
        d.caret_to(Move::LineStart, true);
        assert_eq!(d.editor().unwrap().selected(), "abcde");
        d.caret_to(Move::LineEnd, false);
        assert_eq!(d.editor().unwrap().caret(), 15);
    }

    #[test]
    fn a_paste_that_comes_late_is_dropped() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((110., 110.));
        let (first, single) = d.typing_session().unwrap();
        assert!(!single);
        assert!(d.paste_into(first, "abc"));
        d.finish_edit();
        assert!(!d.paste_into(first, "late"), "the typing is over");
        d.edit_text(id);
        assert!(!d.paste_into(first, "late"), "another typing, of the same text");
        assert_eq!(d.editor().unwrap().text(), "abc");
    }

    #[test]
    fn the_background_switch_is_for_the_text_tool_and_a_selected_text_and_is_one_step() {
        let mut d = doc();
        d.tool = Tool::Select;
        assert_eq!(d.background_shown(), None);
        d.tool = Tool::Text;
        assert_eq!(d.background_shown(), Some(false), "off at first");
        let id = d.begin_text((110., 110.));
        d.type_text("one two three four five six seven eight nine ten eleven twelve");
        d.finish_edit();
        let (rows, plain, steps) = (rows_of(&d, id), d.item(id).unwrap().bounds(), d.undo_depth());
        d.toggle_background();
        let filled = d.item(id).unwrap().bounds();
        assert_eq!(d.undo_depth(), steps + 1);
        assert_eq!(rows_of(&d, id), rows);
        assert!(filled.l < plain.l && filled.t < plain.t && filled.r <= d.sel_f().r, "{filled:?}");
        assert_eq!(d.top_hit((filled.l + 1.0, filled.t + 1.0)), Some(id), "the background is grabbed too");
        d.undo();
        assert_eq!(d.background_shown(), Some(false));
    }

    #[test]
    fn escape_ends_typing_then_the_draft_then_the_selection_and_only_then_is_the_snips() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        d.selected = Some(id);
        assert!(d.escape(), "deselects");
        assert!(!d.escape(), "nothing left: the snip is cancelled");
        d.begin_text((150., 150.));
        d.type_text("a");
        assert!(d.escape(), "finishes the typing");
        assert!(d.editing().is_none());
    }

    #[test]
    fn moving_an_item_moves_every_point_of_it() {
        let it = Item { id: 1, kind: Kind::Pencil(vec![(1., 1.), (5., 7.)]), color: Color(0, 0, 0), width: 3. };
        let m = it.moved((10., -1.));
        assert_eq!(m.kind, Kind::Pencil(vec![(11., 0.), (15., 6.)]));
        assert_eq!(it.bounds(), FRect { l: -0.5, t: -0.5, r: 6.5, b: 8.5 });
    }

    #[test]
    fn ends_of_an_arrow_and_edges_of_a_box_are_grips() {
        let a = Item { id: 1, kind: Kind::arrow((0., 0.), (10., 0.)), color: Color(0, 0, 0), width: 3. };
        assert_eq!(a.grips(1.0).len(), 2);
        let moved = a.with_grip(Grip::End, (10., 4.), true);
        let Kind::Arrow(Shape { b, .. }) = moved.kind else { panic!() };
        assert!((b.1).abs() < 1e-3, "Shift: a step of 45 degrees, here the horizontal");
        let r = Item { id: 2, kind: Kind::rect(FRect { l: 0., t: 0., r: 10., b: 10. }), color: Color(0, 0, 0), width: 3. };
        assert_eq!(r.grips(1.0).len(), 8);
        let t = Item { id: 3, kind: Kind::number((0., 0.), 1, None), color: Color(0, 0, 0), width: 3. };
        assert!(t.grips(1.0).is_empty());
    }

    #[test]
    fn a_numbered_marker_with_arrow_hits_moves_and_drags_its_grips() {
        let it = Item { id: 1, kind: Kind::number((100., 100.), 1, Some((200., 100.))), color: Color(255, 0, 0), width: 15. };
        // hit on disc and on shaft, miss far away
        assert!(it.hit((100., 100.), 4.0));
        assert!(it.hit((160., 101.), 4.0), "hit on arrow shaft");
        assert!(!it.hit((160., 130.), 4.0), "miss off shaft");
        // bounds include both disc and arrow tip
        let b = it.bounds();
        assert!(b.l <= 85.0 && b.r >= 200.0);
        // move translates both disc and tip
        let m = it.moved((10., -20.));
        assert_eq!(m.kind, Kind::number((110., 80.), 1, Some((210., 80.))));
        // grips: Start at disc, End at tip
        assert_eq!(it.grips(1.0), vec![(Grip::Start, (100., 100.)), (Grip::End, (200., 100.))]);
        // dragging Start moves `at`, dragging End moves `tip` (with Shift constraining to 45 deg)
        let s = it.with_grip(Grip::Start, (100., 150.), false);
        assert_eq!(s.kind, Kind::number((100., 150.), 1, Some((200., 100.))));
        let e = it.with_grip(Grip::End, (200., 108.), true);
        let Kind::Number { at, arrow: Some(tip), .. } = e.kind else { panic!() };
        assert_eq!(at, (100., 100.));
        assert!((tip.1 - 100.).abs() < 1e-3, "Shift snaps to horizontal: {tip:?}");
    }

    #[test]
    fn contrast_picks_the_readable_digit_colour() {
        assert_eq!(Color(255, 255, 255).contrast(), Color(0, 0, 0));
        assert_eq!(Color(0, 0, 0).contrast(), Color(255, 255, 255));
        assert_eq!(Color(0xE5, 0x48, 0x4D).contrast(), Color(255, 255, 255));
        assert_eq!(Color(0xFF, 0xC5, 0x3D).contrast(), Color(0, 0, 0));
    }

    #[test]
    fn step_number_label_editing_keeps_marker_on_clear_ignores_newlines_and_undoes() {
        let mut d = doc();
        d.tool = Tool::Number;
        let it = d.new_item(Kind::number((200., 200.), 1, None));
        let id = d.add(it);
        assert!(step_label_pill((200., 200.), 15.0, "", 0.0, false).is_none());
        assert!(step_label_pill((200., 200.), 15.0, "", 0.0, true).is_some());

        // edit label: single-line, backspace works, one undo step
        d.edit_text(id);
        assert_eq!(d.editing(), Some(id));
        assert!(d.type_text("Click\nHere!"));
        assert!(d.backspace());
        d.finish_edit();
        assert!(d.editing().is_none());
        let Kind::Number { label, layout, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(label, "ClickHere");
        assert!(layout.width > 0.0 && layout.height > 0.0);

        // bounds and hit cover the pill area
        let it = d.item(id).unwrap();
        let b = it.bounds();
        assert!(b.r > 200. + it.width + 10.0, "bounds extend across pill: {b:?}");
        assert!(it.hit((b.r - 4.0, 200.), 0.0), "pill right side is hit");
        assert!(!it.hit((b.r + 20.0, 200.), 2.0), "far outside pill is not hit");

        // moved preserves label and label_ext
        let moved = it.moved((10.0, -5.0));
        let Kind::Number { at, label: ml, layout: me, .. } = &moved.kind else { panic!() };
        assert_eq!(*at, (210., 195.));
        assert_eq!(ml, "ClickHere");
        assert_eq!(me, layout);

        // undo/redo restores previous label
        assert!(d.undo());
        let Kind::Number { label, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert!(label.is_empty());
        assert!(d.redo());
        let Kind::Number { label, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(label, "ClickHere");

        // no-op edit pops its undo snapshot
        let depth = d.undo.len();
        d.edit_text(id);
        d.finish_edit();
        assert_eq!(d.undo.len(), depth);

        // clearing label never deletes the numbered marker
        d.edit_text(id);
        for _ in 0..9 {
            d.backspace();
        }
        d.type_text("   ");
        d.finish_edit();
        let Kind::Number { label, layout, .. } = &d.item(id).expect("marker kept").kind else { panic!() };
        assert!(label.is_empty());
        assert_eq!(layout.width, 0.0);
    }

    #[test]
    fn step_connectors_sort_by_number_trim_to_edges_and_skip_overlapping() {
        let mk = |id, at, n, width, color| Item { id, kind: Kind::Number { at, n, arrow: None, label: String::new(), md: false, layout: Default::default() }, color, width };
        // fewer than 2 steps -> empty
        assert!(step_connectors(&[]).is_empty());
        assert!(step_connectors(&[mk(1, (10.0, 10.0), 1, 15.0, Color(255, 0, 0))]).is_empty());

        // out-of-order steps 3, 1, 2 -> sorted 1 -> 2 -> 3
        let items = vec![
            mk(1, (300.0, 100.0), 3, 15.0, Color(0, 0, 255)),
            mk(2, (100.0, 100.0), 1, 15.0, Color(255, 0, 0)),
            mk(3, (200.0, 100.0), 2, 15.0, Color(0, 255, 0)),
        ];
        let conns = step_connectors(&items);
        assert_eq!(conns.len(), 2);
        // 1 -> 2: trimmed by radius + 2 = 17 on each side
        assert!((conns[0].0.0 - 117.0).abs() < 1e-3 && (conns[0].0.1 - 100.0).abs() < 1e-3);
        assert!((conns[0].1.0 - 183.0).abs() < 1e-3 && (conns[0].1.1 - 100.0).abs() < 1e-3);
        assert_eq!(conns[0].2, Color(255, 0, 0));
        assert!((conns[0].3 - (15.0 * 0.18)).abs() < 1e-3);
        // 2 -> 3
        assert!((conns[1].0.0 - 217.0).abs() < 1e-3);
        assert!((conns[1].1.0 - 283.0).abs() < 1e-3);
        assert_eq!(conns[1].2, Color(0, 255, 0));

        // overlapping / too close circles (dist = 30 <= 15 + 15 + 6 = 36) -> skipped
        let close = vec![
            mk(1, (100.0, 100.0), 1, 15.0, Color(255, 0, 0)),
            mk(2, (130.0, 100.0), 2, 15.0, Color(255, 0, 0)),
        ];
        assert!(step_connectors(&close).is_empty());
    }

    #[test]
    fn a_step_connector_stops_at_a_labeled_markers_pill() {
        let labeled = Kind::Number { at: (100.0, 100.0), n: 1, arrow: None, label: "Open".into(), md: false, layout: Arc::new(Layout { width: 40.0, height: 16.0, rows: Vec::new() }) };
        let plain = Kind::number((300.0, 100.0), 2, None);
        let mk = |id, kind| Item { id, kind, color: Color(255, 0, 0), width: 15.0 };
        let pill = step_label_pill((100.0, 100.0), 15.0, "Open", 40.0, false).unwrap();
        let conns = step_connectors(&[mk(1, labeled), mk(2, plain)]);
        assert_eq!(conns.len(), 1);
        assert!((conns[0].0.0 - (pill.r + 2.0)).abs() < 1e-3, "starts past the pill: {:?}", conns[0].0);
        assert!((conns[0].1.0 - 283.0).abs() < 1e-3);
    }

    #[test]
    fn dashed_segments_splits_segment_into_dashes() {
        assert!(dashed_segments((0.0, 0.0), (0.0, 0.0), 6.0, 4.0).is_empty());
        let segs = dashed_segments((0.0, 10.0), (25.0, 10.0), 6.0, 4.0);
        // [0..6], [10..16], [20..25]
        assert_eq!(segs.len(), 3);
        assert!((segs[0].0.0 - 0.0).abs() < 1e-3 && (segs[0].1.0 - 6.0).abs() < 1e-3);
        assert!((segs[1].0.0 - 10.0).abs() < 1e-3 && (segs[1].1.0 - 16.0).abs() < 1e-3);
        assert!((segs[2].0.0 - 20.0).abs() < 1e-3 && (segs[2].1.0 - 25.0).abs() < 1e-3);
    }
    #[test]
    fn styles_are_offered_for_markdown_items_only_and_are_one_step() {
        let mut d = doc();
        d.tool = Tool::Text;
        d.begin_text((110., 110.));
        assert_eq!(d.styles_offered(), None, "markdown off");
        d.type_text("new");
        assert!(!d.style(Button::Mark(markup::Mark::Bold)));
        d.finish_edit();
        d.markdown = true;
        let id = d.begin_text((110., 200.));
        d.type_text("new");
        d.move_caret(|e| e.select_all());
        assert!(d.style(Button::Mark(markup::Mark::Bold)));
        assert_eq!((d.editor().unwrap().text(), d.editor().unwrap().selected()), ("**new**", "new"));
        assert!(d.style_lit(Button::Mark(markup::Mark::Bold)));
        d.undo();
        assert_eq!(d.editor().unwrap().text(), "new");
        assert!(d.style(Button::Block(markup::LineKind::Header(1))));
        d.finish_edit();
        assert_eq!(rows_of(&d, id), vec!["new"], "the sign is gone from the finished text");
    }

    #[test]
    fn a_line_option_is_one_step_for_the_selected_line_and_stays_for_its_tool() {
        use crate::annot::line::{Choice, Dash, End, Look, Route};
        let mut d = doc();
        d.tool = Tool::Rect;
        assert_eq!(d.line_look(), None);
        d.choose_line(Choice::Dash(Dash::Dashed));
        d.tool = Tool::Arrow;
        assert_eq!(d.line_look(), Some(Look::of(Tool::Arrow)), "another tool's buttons choose nothing");
        let it = d.new_item(Kind::arrow((10., 10.), (90., 10.)));
        let id = d.add(it);
        d.selected = Some(id);
        d.tool = Tool::Select;
        let steps = d.undo_depth();
        d.choose_line(Choice::Dash(Dash::Dashed));
        d.choose_line(Choice::Dash(Dash::Dashed));
        assert_eq!(d.undo_depth(), steps + 1, "the same choice again is no step");
        assert!(d.line_look().unwrap().has(Choice::Dash(Dash::Dashed)));
        d.undo();
        assert!(d.line_look().unwrap().has(Choice::Dash(Dash::Solid)));
        // the next arrow is dashed, a line is not touched
        d.selected = None;
        let next = d.new_item(Kind::arrow((0., 0.), (50., 0.)));
        assert!(matches!(next.kind, Kind::Arrow(s) if s.look.dash == Dash::Dashed && s.look.end == End::Arrow));
        d.tool = Tool::Line;
        assert_eq!(d.line_look(), Some(Look::default()));
        d.choose_line(Choice::Route(Route::Curved));
        assert_eq!(d.undo_depth(), steps, "a choice for later is no step");
        assert!(matches!(d.new_item(Kind::line((0., 0.), (50., 0.))).kind, Kind::Line(s) if s.look.route == Route::Curved));
    }

    #[test]
    fn the_line_just_drawn_takes_a_style_a_colour_and_a_size_each_as_one_step() {
        use crate::annot::line::{Choice, Dash, Pieces, drawn};
        let mut d = doc();
        d.tool = Tool::Arrow;
        let it = d.new_item(Kind::arrow((10., 10.), (90., 10.)));
        let id = d.add(it);
        d.selected = Some(id);
        let (steps, red, blue) = (d.undo_depth(), d.items[0].color, Color(0, 0, 255));
        d.choose_line(Choice::Dash(Dash::Dotted));
        d.set_color(blue);
        assert_eq!((d.items.len(), d.undo_depth()), (1, steps + 2));
        // thicker: larger dots, further apart, and a larger head
        let look = |d: &Doc| {
            let it = d.item(id).unwrap();
            let Kind::Arrow(s) = &it.kind else { panic!() };
            let Pieces::Dots(dots) = drawn(s, it.width).pieces else { panic!() };
            (it.width, dots[1].0 - dots[0].0, it.bounds().height())
        };
        let before = look(&d);
        d.set_size(2);
        let after = look(&d);
        assert!(after.0 > before.0 && after.1 > before.1 && after.2 > before.2, "{before:?} {after:?}");
        assert_eq!(d.undo_depth(), steps + 3);
        d.undo();
        d.undo();
        assert!(d.items[0].color == red && d.line_look().unwrap().has(Choice::Dash(Dash::Dotted)));
        d.undo();
        assert!(d.line_look().unwrap().has(Choice::Dash(Dash::Solid)));
    }

    #[test]
    fn changing_the_route_and_back_keeps_the_bends_and_moving_takes_them_along() {
        use crate::annot::line::{Choice, Route};
        let mut d = doc();
        let mut it = d.new_item(Kind::line((10., 10.), (90., 10.)));
        if let Kind::Line(s) = &mut it.kind {
            s.bends = vec![(30., 40.), (60., 5.)];
        }
        let id = d.add(it.clone());
        d.selected = Some(id);
        d.choose_line(Choice::Route(Route::Elbow));
        d.choose_line(Choice::Route(Route::Straight));
        assert_eq!(d.item(id).unwrap().kind, it.kind);
        d.nudge((5., -2.));
        assert!(matches!(&d.item(id).unwrap().kind, Kind::Line(s) if s.a == (15., 8.) && s.bends == [(35., 38.), (65., 3.)]));
    }

    #[test]
    fn a_fill_beside_a_curve_with_a_diamond_lifts_the_whole_curve() {
        use crate::annot::line::{Choice, End, Route};
        let mut d = doc();
        let mut it = d.new_item(Kind::line((10., 100.), (190., 100.)));
        if let Kind::Line(s) = &mut it.kind {
            s.look = s.look.with(Choice::Route(Route::Curved)).with(Choice::End(End::HollowDiamond));
            s.bends = vec![(100., 20.)];
        }
        // an eraser stroke where a straight line would run does not touch the bow, one at its top does
        let erase = |id: u32, p: PtF| Item { id, kind: Kind::Erase(vec![p]), color: Color(0, 0, 0), width: 10. };
        it.id = 1;
        let items = [it.clone(), erase(2, (100., 100.))];
        assert_eq!(split_for_fill(&items, &[]).1.len(), 1, "it goes on top of the fill, whole");
        for p in [(100., 20.), (182., 100.)] {
            let items = [it.clone(), erase(2, p)];
            assert!(split_for_fill(&items, &[]).1.is_empty(), "{p:?}");
        }
    }

    fn boxed_doc() -> Doc {
        let mut d = Doc::new(Rect::new(0, 0, 600, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0));
        d.tool = Tool::Rect;
        d
    }

    fn boxed_item(d: &mut Doc, with: impl FnOnce(&mut Boxed)) -> Item {
        let mut it = d.new_item(Kind::rect(FRect { l: 100.0, t: 100.0, r: 300.0, b: 200.0 }));
        if let Kind::Boxed(b) = &mut it.kind {
            with(b);
        }
        it
    }

    #[test]
    fn a_rectangle_is_picked_on_its_border_and_a_filled_one_inside_too() {
        let mut d = boxed_doc();
        let round = boxed_item(&mut d, |b| b.look.radius = 40.0);
        let corner = (100.0 + 40.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2), 100.0 + 40.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2));
        assert!(round.hit(corner, 2.0), "the curve");
        assert!(!round.hit((100.0, 100.0), 2.0), "not where the sharp corner was");
        assert!(!round.hit((200.0, 150.0), 2.0), "nor inside");
        for pattern in Pattern::ALL {
            let filled = boxed_item(&mut d, |b| b.look.pattern = Some(pattern));
            assert!(filled.hit((200.0, 150.0), 2.0) && !filled.hit((200.0, 250.0), 2.0), "{pattern:?}");
        }
    }

    #[test]
    fn a_fill_comes_beside_a_rounded_corner_but_not_into_a_patterned_rectangle() {
        let mut d = boxed_doc();
        let round = boxed_item(&mut d, |b| b.look.radius = 40.0);
        let small = [Part::Area(FRect { l: 99.0, t: 99.0, r: 101.0, b: 101.0 })];
        let inside = [Part::Area(FRect { l: 190.0, t: 140.0, r: 210.0, b: 160.0 })];
        assert!(!touch(&parts_of(&round), &small), "the cut corner is free");
        assert!(touch(&parts_of(&boxed_item(&mut d, |_| {})), &small), "the sharp one is not");
        assert!(!touch(&parts_of(&round), &inside));
        let filled = boxed_item(&mut d, |b| b.look.pattern = Some(Pattern::Dots));
        assert!(touch(&parts_of(&filled), &inside), "a pattern is kept whole");
    }

    #[test]
    fn a_rectangle_choice_is_one_step_the_same_again_none_and_a_colour_turns_hachure_on() {
        let mut d = boxed_doc();
        let (line, ellipse) = (d.new_item(Kind::line((0.0, 0.0), (50.0, 0.0))), d.new_item(Kind::ellipse(FRect { l: 0.0, t: 0.0, r: 50.0, b: 50.0 })));
        let it = boxed_item(&mut d, |_| {});
        let (line, ellipse) = ((line.id, d.add(line.clone()), line), (ellipse.id, d.add(ellipse.clone()), ellipse));
        let id = d.add(it);
        d.selected = Some(id);
        let look = |d: &Doc| if let Kind::Boxed(b) = &d.item(id).unwrap().kind { b.look } else { panic!() };
        let steps = d.undo_depth();
        d.choose_box(BoxChoice::Paint(Some(Color(255, 197, 61))));
        assert_eq!((look(&d).pattern, look(&d).paint, d.undo_depth()), (Some(Pattern::Hachure), Some(Color(255, 197, 61)), steps + 1));
        d.choose_box(BoxChoice::Pattern(Some(Pattern::Hachure)));
        assert_eq!(d.undo_depth(), steps + 1, "what is chosen already");
        d.choose_box(BoxChoice::Dash(line::Dash::Dashed));
        d.choose_box(BoxChoice::Corners(2));
        assert_eq!((look(&d).dash, look(&d).radius, d.undo_depth()), (line::Dash::Dashed, 24.0, steps + 3));
        assert_eq!((d.item(line.0), d.item(ellipse.0)), (Some(&line.2), Some(&ellipse.2)), "others are untouched");
        // the next rectangle has them too
        let next = boxed_item(&mut d, |_| {});
        assert!(matches!(&next.kind, Kind::Boxed(b) if b.look == look(&d)));
        assert!(d.undo() && d.undo() && d.undo());
        assert_eq!(look(&d), BoxLook::default());
        // a selected line offers nothing to the select tool
        d.tool = Tool::Select;
        d.selected = Some(line.0);
        assert_eq!(d.box_look(), None);
        d.choose_box(BoxChoice::Pattern(None));
        // and without a selection the tool's next one is chosen for
        (d.tool, d.selected) = (Tool::Rect, None);
        d.choose_box(BoxChoice::Pattern(Some(Pattern::Dots)));
        assert_eq!(d.box_look().map(|l| l.pattern), Some(Some(Pattern::Dots)));
    }

    /// The ids in the order they are painted in.
    fn painted(d: &Doc) -> Vec<u32> {
        paint_order(&d.items).iter().map(|i| i.id).collect()
    }

    /// A document with, in this order, what `kinds` says, each across the place of the rectangle `boxed_item` makes.
    fn stacked(kinds: &[Option<Kind>]) -> (Doc, Vec<u32>) {
        let mut d = boxed_doc();
        let ids = kinds
            .iter()
            .map(|k| {
                let it = match k {
                    Some(k) => d.new_item(k.clone()),
                    None => boxed_item(&mut d, |b| b.look.pattern = Some(Pattern::Solid)),
                };
                d.add(it)
            })
            .collect();
        (d, ids)
    }

    #[test]
    fn a_rectangle_moves_past_the_next_drawing_it_touches_each_as_one_step() {
        let across = |y: f32| Some(Kind::arrow((50.0, y), (350.0, y)));
        let away = Some(Kind::line((400.0, 300.0), (500.0, 300.0)));
        let (mut d, ids) = stacked(&[across(120.0), across(160.0), away.clone(), None]);
        let [a, b, far, r] = ids[..] else { panic!() };
        d.selected = Some(r);
        let steps = d.undo_depth();
        d.reorder(Layer::Backward);
        assert_eq!((painted(&d), d.undo_depth()), (vec![a, r, b, far], steps + 1), "past the one it touches, not only the one far away");
        d.reorder(Layer::Backward);
        assert_eq!(painted(&d), [r, a, b, far]);
        d.reorder(Layer::Backward);
        assert_eq!(d.undo_depth(), steps + 2, "nowhere further: no step");
        d.reorder(Layer::Front);
        assert_eq!(painted(&d), [a, b, r, far]);
        d.reorder(Layer::Back);
        assert_eq!(painted(&d), [r, a, b, far]);
        d.reorder(Layer::Forward);
        assert_eq!(painted(&d), [a, r, b, far]);
        assert!(d.undo());
        assert_eq!(painted(&d), [r, a, b, far]);
    }

    #[test]
    fn a_rectangle_never_crosses_what_changed_the_picture_where_it_lies() {
        let across = Some(Kind::arrow((50.0, 150.0), (350.0, 150.0)));
        let over = FRect { l: 150.0, t: 80.0, r: 200.0, b: 220.0 };
        let piece = || Kind::piece((150.0, 120.0), Bitmap::new(20, 20, vec![0; 1600]));
        for cover in [piece(), Kind::Fill(over), Kind::Erase(vec![(100.0, 90.0), (100.0, 220.0)]), Kind::Lens { at: (300.0, 150.0) }] {
            // later than the rectangle: it cannot come to the front of it
            let (mut d, ids) = stacked(&[None, Some(cover.clone()), across.clone()]);
            d.selected = Some(ids[0]);
            d.reorder(Layer::Front);
            assert_eq!(painted(&d), ids, "{cover:?}");
            // earlier than it: it cannot go to the back of it
            let (mut d, ids) = stacked(&[across.clone(), Some(cover.clone()), None]);
            d.selected = Some(ids[2]);
            d.reorder(Layer::Back);
            assert_eq!(painted(&d), ids, "{cover:?}");
        }
        // a background fill: the rectangle stays above it
        let (mut d, ids) = stacked(std::slice::from_ref(&across));
        d.recolour((0.0, 0.0), Bitmap::new(600, 400, vec![0; 600 * 400 * 4]));
        let mut it = boxed_item(&mut d, |_| {});
        it.color = Color(0, 0, 255);
        let r = d.add(it);
        d.selected = Some(r);
        // (the fill lifted the arrow over itself: the rectangle goes behind the arrow and no further)
        let fill = painted(&d)[0];
        d.reorder(Layer::Back);
        assert_eq!(painted(&d), [fill, r, ids[0]]);
        d.reorder(Layer::Back);
        assert_eq!(painted(&d), [fill, r, ids[0]]);
    }

    #[test]
    fn a_censor_stays_under_a_moved_rectangle() {
        let censor = Some(Kind::Censor { r: FRect { l: 150.0, t: 120.0, r: 200.0, b: 180.0 }, mode: CensorMode::Solid });
        let (mut d, ids) = stacked(&[Some(Kind::arrow((50.0, 150.0), (350.0, 150.0))), censor, None]);
        d.selected = Some(ids[2]);
        d.reorder(Layer::Back);
        let order = painted(&d);
        let place = |id| order.iter().position(|i| *i == id).unwrap();
        assert!(place(ids[1]) < place(ids[2]) && place(ids[2]) < place(ids[0]), "{order:?}");
    }

    #[test]
    fn text_reaching_out_of_its_rectangle_is_part_of_what_it_paints() {
        let mut b = Boxed::new(FRect { l: 200.0, t: 200.0, r: 300.0, b: 240.0 });
        (b.em, b.text) = (22.0, "words that reach far out of so small a box".to_string());
        let mut it = Item { id: 1, kind: Kind::Boxed(b), color: Color(255, 0, 0), width: 4.0 };
        it.relayout(false);
        assert!(parts_of(&it).iter().any(|p| matches!(p, Part::Area(a) if a.b > 280.0)));
    }

    fn shape_item(d: &mut Doc, id: &str, r: FRect, with: impl FnOnce(&mut Boxed)) -> Item {
        d.tool = Tool::Shape;
        d.shape = crate::annot::shapes::entry_named(id).unwrap();
        let mut it = d.new_item(Kind::shape(r, d.shape, d.unit));
        if let Kind::Boxed(b) = &mut it.kind {
            with(b);
        }
        it.relayout(false);
        it
    }

    fn boxed_of(it: &Item) -> &Boxed {
        match &it.kind {
            Kind::Boxed(b) => b,
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn the_ellipse_tool_keeps_its_own_choices() {
        use crate::annot::line::Dash;
        let mut d = boxed_doc();
        d.tool = Tool::Ellipse;
        assert!(!d.corners_offered());
        d.choose_box(BoxChoice::Dash(Dash::Dashed));
        let ellipse = d.new_item(Kind::ellipse(FRect { l: 0.0, t: 0.0, r: 50.0, b: 50.0 }));
        d.tool = Tool::Rect;
        let rect = d.new_item(Kind::rect(FRect { l: 0.0, t: 0.0, r: 50.0, b: 50.0 }));
        assert_eq!((boxed_of(&ellipse).look.dash, boxed_of(&rect).look.dash), (Dash::Dashed, Dash::Solid));
        d.tool = Tool::Shape;
        assert_eq!(d.box_look().map(|l| l.dash), Some(Dash::Solid));
    }

    #[test]
    fn a_shapes_corners_are_its_own_and_only_rectangles_have_them() {
        let mut d = boxed_doc();
        let r = FRect { l: 100.0, t: 100.0, r: 300.0, b: 200.0 };
        let round = shape_item(&mut d, "roundrect", r, |_| {});
        assert_eq!(boxed_of(&round).radius(), CORNERS[2]);
        assert_eq!(boxed_of(&shape_item(&mut d, "process", r, |_| {})).radius(), 0.0);
        let id = d.add(round.clone());
        d.selected = Some(id);
        assert!(d.corners_offered());
        d.choose_box(BoxChoice::Corners(0));
        assert_eq!(boxed_of(d.item(id).unwrap()).radius(), 0.0);
        assert_eq!(boxed_of(&shape_item(&mut d, "roundrect", r, |_| {})).radius(), CORNERS[2], "the next one is large again");
        let hexagon = shape_item(&mut d, "hexagon", r, |_| {});
        assert!(boxed_of(&hexagon).radius() == 0.0 && hexagon.grips(1.0).iter().all(|(g, _)| *g != Grip::Round));
        let id = d.add(hexagon);
        d.selected = Some(id);
        assert!(!d.corners_offered());
        // without a selection the Shapes tool offers none either
        d.selected = None;
        assert!(!d.corners_offered());
    }

    #[test]
    fn a_shape_is_picked_on_its_outline_its_inner_lines_and_where_it_is_filled() {
        let mut d = boxed_doc();
        let r = FRect { l: 100.0, t: 100.0, r: 300.0, b: 200.0 };
        let arrow = shape_item(&mut d, "rightarrow", r, |_| {});
        // on the shaft's upper edge, not at the box's corner above it, not inside
        assert!(arrow.hit((150.0, 125.0), 2.0) && !arrow.hit((150.0, 100.0), 2.0) && !arrow.hit((150.0, 150.0), 2.0));
        let filled = shape_item(&mut d, "rightarrow", r, |b| b.look.ground = Some(Color(1, 2, 3)));
        assert!(filled.hit((150.0, 150.0), 2.0) && !filled.hit((150.0, 110.0), 2.0), "beside the shaft");
        let frame = shape_item(&mut d, "frame", r, |b| b.look.pattern = Some(Pattern::Solid));
        assert!(frame.hit((106.0, 150.0), 2.0) && !frame.hit((200.0, 150.0), 2.0), "not in the hole");
        let cube = shape_item(&mut d, "cube", r, |_| {});
        assert!(cube.hit((200.0, 125.0), 2.0), "an inner edge");
        // a frame's hole is its body all the same, and an arrow's notch is not
        assert!(boxed_of(&frame).in_body((200.0, 150.0)) && !boxed_of(&arrow).in_body((150.0, 110.0)));
    }

    #[test]
    fn a_fill_counts_a_filled_shape_whole_and_an_open_one_by_its_lines() {
        let mut d = boxed_doc();
        let r = FRect { l: 100.0, t: 100.0, r: 300.0, b: 200.0 };
        let middle = vec![Part::Area(FRect { l: 195.0, t: 145.0, r: 205.0, b: 155.0 })];
        let open = shape_item(&mut d, "diamond", r, |_| {});
        assert!(!touch(&parts_of(&open), &middle));
        let patterned = shape_item(&mut d, "diamond", r, |b| b.look.pattern = Some(Pattern::Dots));
        let grounded = shape_item(&mut d, "diamond", r, |b| b.look.ground = Some(Color(1, 2, 3)));
        assert!(touch(&parts_of(&patterned), &middle) && touch(&parts_of(&grounded), &middle));
        assert!(grounded.kind.hides() && !patterned.kind.hides());
        assert!(boxed_of(&grounded).filled() && boxed_of(&grounded).solid() && !boxed_of(&patterned).solid());
        // text in the background's colour is set off by black or white, unless a solid fill of another colour lies over it
        let red = Color(255, 0, 0);
        let b = boxed_of(&shape_item(&mut d, "diamond", r, |b| b.look.ground = Some(red))).clone();
        assert_eq!(b.ink(red), red.contrast());
        let mut over = b;
        (over.look.pattern, over.look.paint) = (Some(Pattern::Solid), Some(Color(1, 2, 3)));
        assert_eq!(over.ink(red), red);
    }

    #[test]
    fn text_stands_in_each_forms_own_box() {
        let mut d = boxed_doc();
        let r = FRect { l: 100.0, t: 100.0, r: 300.0, b: 500.0 };
        let mut typed = |id: &str| {
            let it = shape_item(&mut d, id, r, |b| {
                (b.text, b.look.va) = ("Hi".into(), crate::annot::text_layout::Align::Start);
            });
            (boxed_of(&it).text_origin(it.width), boxed_of(&it).inner(it.width))
        };
        // below the can's lid, which is 50 high here
        assert!(typed("can").0.1 >= 150.0);
        // in the lower left of a right triangle, not in the empty half
        let (origin, inner) = typed("righttriangle");
        assert!(origin.1 > 300.0 && inner.r < 220.0, "{origin:?} {inner:?}");
        // in the frame's hole
        let (origin, inner) = typed("frame");
        assert!(origin.1 > 125.0 && inner.l > 125.0 && inner.r < 275.0);
    }

    #[test]
    fn a_call_out_is_picked_by_its_leader_and_not_between_body_and_tip() {
        let mut d = boxed_doc();
        let r = FRect { l: 200.0, t: 100.0, r: 300.0, b: 160.0 };
        // a leader with a corner: away from the straight line between box and tip
        let it = shape_item(&mut d, "callout2", r, |b| *b = b.with_tip((60.0, 300.0)));
        let g = boxed_of(&it).geometry();
        let leader = &g.lines[0];
        let on = |i: usize| ((leader[i].0 + leader[i + 1].0) / 2.0, (leader[i].1 + leader[i + 1].1) / 2.0);
        assert!((0..leader.len() - 1).all(|i| it.hit(on(i), 2.0)));
        let between = (180.0, 260.0);
        assert!(!it.hit(between, 2.0));
        let around = |p: PtF| vec![Part::Area(FRect { l: p.0 - 3.0, t: p.1 - 3.0, r: p.0 + 3.0, b: p.1 + 3.0 })];
        assert!(!touch(&parts_of(&it), &around(between)), "a fill there does not meet it");
        assert!(touch(&parts_of(&it), &around(on(0))));
        // a bubble's tail is covered inside too
        let bubble = shape_item(&mut d, "bubblerect", r, |b| *b = b.with_tip((230.0, 300.0)));
        assert!(touch(&parts_of(&bubble), &around((231.0, 280.0))) && !touch(&parts_of(&bubble), &around((300.0, 260.0))));
    }

    // ---- texts on lines

    fn named_line(d: &mut Doc, tool: Tool, a: PtF, b: PtF, text: &str) -> u32 {
        d.tool = tool;
        let item = d.new_item(if tool == Tool::Arrow { Kind::arrow(a, b) } else { Kind::line(a, b) });
        let id = d.add(item);
        d.edit_text(id);
        d.type_text(text);
        d.finish_edit();
        id
    }

    fn label_of(d: &Doc, id: u32) -> &Label {
        let (Kind::Arrow(s) | Kind::Line(s)) = &d.item(id).unwrap().kind else { panic!() };
        &s.label
    }

    #[test]
    fn a_lines_text_is_one_step_emptied_it_goes_and_the_line_stays_and_it_moves_with_the_line() {
        let mut d = doc();
        let id = named_line(&mut d, Tool::Arrow, (100., 200.), (400., 200.), "place order");
        assert_eq!((label_of(&d, id).text.as_str(), d.selected, d.undo_depth()), ("place order", Some(id), 2));
        assert!(label_of(&d, id).layout.width > 40.0 && label_of(&d, id).look.side == line::Side::Above);
        let bounds = d.item(id).unwrap().bounds();
        assert!(bounds.t < 180.0, "the text is part of it: {bounds:?}");
        let moved = d.item(id).unwrap().moved((10., 20.));
        let Kind::Arrow(s) = &moved.kind else { panic!() };
        assert_eq!(s.label.text, "place order");
        // emptied: the line as it was
        d.edit_text(id);
        d.edit(|e| {
            e.select_all();
            e.delete_back(false)
        });
        d.finish_edit();
        assert_eq!((label_of(&d, id).text.as_str(), d.items.len(), d.undo_depth()), ("", 1, 3));
        assert!(d.undo() && label_of(&d, id).text == "place order");
        // typing that changes nothing is no step
        d.edit_text(id);
        d.finish_edit();
        assert_eq!(d.undo_depth(), 2);
    }

    #[test]
    fn a_choice_for_a_text_is_one_step_and_passes_to_the_next_lines_of_its_tool_only() {
        let mut d = doc();
        let arrow = named_line(&mut d, Tool::Arrow, (100., 200.), (400., 200.), "a");
        d.tool = Tool::Select;
        let depth = d.undo_depth();
        d.choose_label(LabelChoice::Side(line::Side::Below));
        d.choose_label(LabelChoice::Side(line::Side::Below));
        d.choose_label(LabelChoice::Size(crate::annot::boxed::TextSize::XL));
        assert_eq!(d.undo_depth(), depth + 2);
        assert_eq!((label_of(&d, arrow).em, d.item(arrow).unwrap().width), (44.0, 4.0), "the line keeps its width");
        d.set_size(2);
        assert_eq!(label_of(&d, arrow).em, 44.0, "the bar's sizes change the line only");
        d.move_label(arrow, Place::At(0.2));
        let next = named_line(&mut d, Tool::Arrow, (100., 300.), (400., 300.), "b");
        assert_eq!((label_of(&d, next).look.side, label_of(&d, next).look.place, label_of(&d, next).em), (line::Side::Below, Place::Centre, 44.0));
        let other = named_line(&mut d, Tool::Line, (100., 400.), (400., 400.), "c");
        assert_eq!((label_of(&d, other).look.side, label_of(&d, other).em), (line::Side::Above, 22.0));
        // no strip without a text, and none to choose for
        d.tool = Tool::Line;
        let bare = d.new_item(Kind::line((0., 0.), (100., 0.)));
        let bare = d.add(bare);
        d.selected = Some(bare);
        assert!(d.label_shown().is_none());
    }

    #[test]
    fn the_handle_in_the_middle_is_not_there_where_the_text_covers_it() {
        let mut d = doc();
        let id = named_line(&mut d, Tool::Line, (100., 200.), (400., 200.), "place order");
        let kinds = |d: &Doc| d.grips_of(d.item(id).unwrap()).into_iter().map(|g| g.0).collect::<Vec<_>>();
        assert!(kinds(&d).contains(&Grip::NewBend(0)), "above the line the text covers nothing");
        d.choose_label(LabelChoice::Side(line::Side::On));
        assert_eq!(kinds(&d), [Grip::Start, Grip::End]);
    }

    #[test]
    fn a_fill_takes_a_named_line_whole() {
        let mut d = doc();
        let id = named_line(&mut d, Tool::Line, (100., 200.), (400., 200.), "place order");
        let at = d.label_shown().unwrap().2;
        let it = d.item(id).unwrap().clone();
        // an eraser stroke on the letters alone holds the line down with it; one beside them does not
        let erase = |p: PtF| Item { id: 99, kind: Kind::Erase(vec![p]), color: Color(0, 0, 0), width: 4. };
        let on_text = [it.clone(), erase((at.centre.0, at.centre.1 - at.h / 2.0 + 3.0))];
        assert!(split_for_fill(&on_text, &[]).1.is_empty());
        let beside = [it, erase((at.centre.0, at.centre.1 - 60.0))];
        assert_eq!(split_for_fill(&beside, &[]).1.len(), 1);
    }

    #[test]
    fn the_arrow_keys_take_a_lines_text_along() {
        let mut d = doc();
        let id = named_line(&mut d, Tool::Line, (100., 200.), (400., 200.), "go");
        let before = d.label_shown().unwrap().2.centre;
        assert!(d.nudge((3., -2.)));
        assert_eq!(d.label_shown().unwrap().2.centre, (before.0 + 3., before.1 - 2.));
        assert_eq!(label_of(&d, id).text, "go");
    }
}
