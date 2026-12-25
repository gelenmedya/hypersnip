//! The annotations of a snip as a model, pure: the vector items with their ids and z-order, the selection of the snip itself, the
//! current tool and style, hit-testing, the handles and the undo history. Nothing here knows about windows, GPUI or pixels of a
//! picture: the overlay draws what this says, and `raster.rs` draws the same items onto the captured pixels for the file.
//!
//! COORDINATES. Everything is in device pixels of the VIRTUAL SCREEN, as `f32` (the rectangle of the snip is whole pixels, the items
//! may sit between them). So an item that was drawn over a 150 % monitor and one over a 100 % monitor are in the same space, and the
//! export is a plain subtraction of the snip's origin. Widths are device pixels too, fixed when the item is made: [`Doc::unit`] is the
//! scale of the monitor the snip began on, and the three sizes of the tool bar are multiples of it, so a stroke looks the same size on
//! the screen it was drawn on and is exactly that many pixels in the file.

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
    Arrow,
    Line,
    Rect,
    Ellipse,
    Text,
    Pencil,
    Marker,
    Number,
    Censor,
    Spotlight,
    Crop,
    Picker,
}

impl Tool {
    /// The bar's order.
    pub const ALL: [Tool; 13] =
        [Tool::Select, Tool::Arrow, Tool::Line, Tool::Rect, Tool::Ellipse, Tool::Text, Tool::Pencil, Tool::Marker, Tool::Number, Tool::Censor, Tool::Spotlight, Tool::Crop, Tool::Picker];

    /// The single letter that picks it.
    pub fn letter(self) -> char {
        match self {
            Tool::Select => 'S',
            Tool::Arrow => 'A',
            Tool::Line => 'L',
            Tool::Rect => 'R',
            Tool::Ellipse => 'O',
            Tool::Text => 'T',
            Tool::Pencil => 'P',
            Tool::Marker => 'M',
            Tool::Number => 'N',
            Tool::Censor => 'B',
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NumberStyle {
    #[default]
    Digits,
    Letters,
}

/// Formats a step number according to its style (1 -> "1" or "A", 27 -> "27" or "AA").
pub fn format_step(n: u32, style: NumberStyle) -> String {
    match style {
        NumberStyle::Digits => n.to_string(),
        NumberStyle::Letters => {
            let mut v = n.max(1);
            let mut chars = Vec::new();
            while v > 0 {
                v -= 1;
                chars.push((b'A' + (v % 26) as u8) as char);
                v /= 26;
            }
            chars.reverse();
            chars.into_iter().collect()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Arrow { a: PtF, b: PtF },
    Line { a: PtF, b: PtF },
    Rect(FRect),
    Ellipse(FRect),
    /// `at` is the top-left of the text's box; `ext` its measured size.
    Text { at: PtF, text: String, ext: (f32, f32) },
    Pencil(Vec<PtF>),
    Marker(Vec<PtF>),
    Number { at: PtF, n: u32, style: NumberStyle, label: String, label_ext: (f32, f32) },
    Censor { r: FRect, mode: CensorMode },
    Spotlight(FRect),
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
/// The marker (highlighter) is this many times wider than the stroke of the same size, and translucent.
pub const MARKER_FACTOR: f32 = 4.0;
pub const MARKER_ALPHA: f32 = 0.38;
/// How dark a spotlight dims what is outside it.
pub const SPOTLIGHT_DIM: f32 = 0.6;
/// The line height of text, in em.
pub const LINE_HEIGHT: f32 = 1.25;

/// The text's box: the widest line and the lines' height, from the em. The overlay and the export both place text by its top-left, so
/// this only has to be right for the hit-test and the selection box; it is the system font's measure when that is available.
pub fn text_extent(text: &str, em: f32) -> (f32, f32) {
    let lines = text.split('\n').count().max(1) as f32;
    let h = lines * em * LINE_HEIGHT;
    let w = crate::annot::gdi_text::measure(text, em).unwrap_or_else(|| text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32 * em * 0.55);
    (w.max(em * 0.5), h)
}

/// The font size of a numbered marker's optional label, in device px.
pub fn step_label_font(radius: f32) -> f32 {
    (radius * 0.95).max(11.0)
}

/// The unified rounded capsule rect for a numbered marker with a label (or while editing its label).
/// Returns `None` when the marker has no label and is not being edited.
pub fn step_label_pill(at: PtF, radius: f32, label: &str, label_ext: (f32, f32), editing: bool) -> Option<FRect> {
    if label.is_empty() && !editing {
        return None;
    }
    let pad_left = radius * 0.35;
    let pad_right = radius * 0.65;
    let text_w = if label.is_empty() { step_label_font(radius) * 0.6 } else { label_ext.0 };
    Some(FRect {
        l: at.0 - radius,
        t: at.1 - radius,
        r: at.0 + radius + pad_left + text_w + pad_right,
        b: at.1 + radius,
    })
}

impl Item {
    /// The area the item covers, with its stroke (for the handles' box, hit-testing and the selection frame).
    pub fn bounds(&self) -> FRect {
        let pad = match &self.kind {
            Kind::Marker(_) => self.width * MARKER_FACTOR / 2.0,
            Kind::Text { .. } | Kind::Number { .. } | Kind::Censor { .. } | Kind::Spotlight(_) => 0.0,
            _ => self.width / 2.0,
        };
        let pts = |v: &[PtF]| {
            let mut it = v.iter();
            let f = it.next().copied().unwrap_or((0.0, 0.0));
            it.fold(FRect::from_pts(f, f), |acc, p| acc.union(&FRect::from_pts(*p, *p)))
        };
        let r = match &self.kind {
            Kind::Arrow { a, b } | Kind::Line { a, b } => FRect::from_pts(*a, *b),
            Kind::Rect(r) | Kind::Ellipse(r) | Kind::Spotlight(r) => *r,
            Kind::Censor { r, .. } => *r,
            Kind::Text { at, ext, .. } => FRect { l: at.0, t: at.1, r: at.0 + ext.0, b: at.1 + ext.1 },
            Kind::Pencil(v) | Kind::Marker(v) => pts(v),
            Kind::Number { at, label, label_ext, .. } => {
                step_label_pill(*at, self.width, label, *label_ext, false)
                    .unwrap_or(FRect { l: at.0 - self.width, t: at.1 - self.width, r: at.0 + self.width, b: at.1 + self.width })
            }
        };
        r.inflate(pad)
    }

    /// Whether `p` is on the item, within `tol` px.
    pub fn hit(&self, p: PtF, tol: f32) -> bool {
        let half = self.width / 2.0;
        match &self.kind {
            Kind::Arrow { a, b } | Kind::Line { a, b } => dist_to_segment(p, *a, *b) <= half + tol,
            // (an outline is picked on its border, so that an item inside a big rectangle can still be picked)
            Kind::Rect(r) => {
                let outer = r.inflate(half + tol);
                let inner = r.inflate(-(half + tol));
                outer.contains(p) && !(inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(p))
            }
            Kind::Ellipse(r) => {
                let (cx, cy) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
                let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                if rx <= 0.0 || ry <= 0.0 {
                    return false;
                }
                // (the normalised radius, then back to pixels along the ray: close enough for a pick)
                let k = (((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2)).sqrt();
                let r_px = rx.min(ry);
                (k - 1.0).abs() * r_px <= half + tol
            }
            Kind::Text { .. } | Kind::Censor { .. } | Kind::Spotlight(_) => self.bounds().inflate(tol).contains(p),
            Kind::Pencil(v) => polyline_hit(v, p, half + tol),
            Kind::Marker(v) => polyline_hit(v, p, half * MARKER_FACTOR + tol),
            Kind::Number { at, label, label_ext, .. } => {
                ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2)).sqrt() <= self.width + tol
                    || step_label_pill(*at, self.width, label, *label_ext, false).is_some_and(|pill| pill.inflate(tol).contains(p))
            }
        }
    }

    /// The same item moved by `d`.
    pub fn moved(&self, d: PtF) -> Item {
        let mv = |p: PtF| (p.0 + d.0, p.1 + d.1);
        let kind = match &self.kind {
            Kind::Arrow { a, b } => Kind::Arrow { a: mv(*a), b: mv(*b) },
            Kind::Line { a, b } => Kind::Line { a: mv(*a), b: mv(*b) },
            Kind::Rect(r) => Kind::Rect(r.translate(d)),
            Kind::Ellipse(r) => Kind::Ellipse(r.translate(d)),
            Kind::Text { at, text, ext } => Kind::Text { at: mv(*at), text: text.clone(), ext: *ext },
            Kind::Pencil(v) => Kind::Pencil(v.iter().map(|p| mv(*p)).collect()),
            Kind::Marker(v) => Kind::Marker(v.iter().map(|p| mv(*p)).collect()),
            Kind::Number { at, n, style, label, label_ext } => {
                Kind::Number { at: mv(*at), n: *n, style: *style, label: label.clone(), label_ext: *label_ext }
            }
            Kind::Censor { r, mode } => Kind::Censor { r: r.translate(d), mode: *mode },
            Kind::Spotlight(r) => Kind::Spotlight(r.translate(d)),
        };
        Item { kind, ..self.clone() }
    }

    /// What the item can be dragged by besides its body: the two ends of a line or an arrow, the eight handles of a rectangle.
    pub fn grips(&self) -> Vec<(Grip, PtF)> {
        match &self.kind {
            Kind::Arrow { a, b } | Kind::Line { a, b } => vec![(Grip::Start, *a), (Grip::End, *b)],
            Kind::Rect(r) | Kind::Ellipse(r) | Kind::Spotlight(r) | Kind::Censor { r, .. } => handle_points(*r).into_iter().map(|(h, p)| (Grip::Edge(h), p)).collect(),
            _ => Vec::new(),
        }
    }

    /// The item with one grip dragged to `p` (`square`: Shift, keeps a rectangle square and a line on a 45 degree step).
    pub fn with_grip(&self, grip: Grip, p: PtF, square: bool) -> Item {
        let kind = match (&self.kind, grip) {
            (Kind::Arrow { b, .. }, Grip::Start) => Kind::Arrow { a: if square { constrain_line(*b, p) } else { p }, b: *b },
            (Kind::Arrow { a, .. }, Grip::End) => Kind::Arrow { a: *a, b: if square { constrain_line(*a, p) } else { p } },
            (Kind::Line { b, .. }, Grip::Start) => Kind::Line { a: if square { constrain_line(*b, p) } else { p }, b: *b },
            (Kind::Line { a, .. }, Grip::End) => Kind::Line { a: *a, b: if square { constrain_line(*a, p) } else { p } },
            (Kind::Rect(r), Grip::Edge(h)) => Kind::Rect(resize_rect(*r, h, p, square)),
            (Kind::Ellipse(r), Grip::Edge(h)) => Kind::Ellipse(resize_rect(*r, h, p, square)),
            (Kind::Spotlight(r), Grip::Edge(h)) => Kind::Spotlight(resize_rect(*r, h, p, square)),
            (Kind::Censor { r, mode }, Grip::Edge(h)) => Kind::Censor { r: resize_rect(*r, h, p, square), mode: *mode },
            (k, _) => k.clone(),
        };
        Item { kind, ..self.clone() }
    }
}

/// Which part of an item or of the snip's rectangle is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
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

/// Connector arrows between consecutive numbered markers (`1 -> 2 -> 3`), trimmed to their circle edges.
/// Overlapping or nearly-touching circles are skipped.
pub fn step_connectors(items: &[Item]) -> Vec<(PtF, PtF, Color, f32)> {
    let mut steps: Vec<(u32, PtF, f32, Color, Option<FRect>)> = items
        .iter()
        .filter_map(|it| match &it.kind {
            Kind::Number { at, n, label, label_ext, .. } => Some((*n, *at, it.width, it.color, step_label_pill(*at, it.width, label, *label_ext, false))),
            _ => None,
        })
        .collect();
    steps.sort_by_key(|s| s.0);
    let mut out = Vec::new();
    for pair in steps.windows(2) {
        let (_, a_at, a_w, a_col, a_pill) = pair[0];
        let (_, b_at, b_w, _, b_pill) = pair[1];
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
            out.push((start, end, a_col, stroke_w));
        }
    }
    out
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
    number_next: u32,
}

const HISTORY: usize = 100;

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
    /// Next step number to place with the Number tool.
    pub number_next: u32,
    pub number_style: NumberStyle,
    /// Whether consecutive numbered markers (`1 -> 2 -> 3`) are linked with dashed connector arrows.
    pub connect_steps: bool,
    /// The item being drawn now (not in `items` until the button comes up).
    pub draft: Option<Item>,
    /// The rectangle the crop tool is dragging (the snip's rectangle becomes it when the button comes up).
    pub crop_draft: Option<FRect>,
    /// The text item being typed into.
    pub editing: Option<u32>,
    /// The text item being edited was made by this edit (an empty one is dropped, and the history entry of its making with it).
    edit_fresh: bool,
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
            number_next: 1,
            number_style: NumberStyle::Digits,
            connect_steps: false,
            draft: None,
            crop_draft: None,
            editing: None,
            edit_fresh: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The reach of a click on a thin thing, device px.
    pub fn tolerance(&self) -> f32 {
        6.0 * self.unit
    }

    pub fn sel_f(&self) -> FRect {
        FRect::of(self.sel)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// How many steps an undo can go back.
    #[cfg(test)]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn snap(&self) -> Snap {
        Snap { sel: self.sel, items: self.items.clone(), next_id: self.next_id, number_next: self.number_next }
    }

    /// Call BEFORE a change: what is now becomes the state an undo returns to, and what was undone can no longer be redone.
    pub fn push_undo(&mut self) {
        let s = self.snap();
        self.undo.push(s);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, s: Snap) {
        self.sel = s.sel;
        self.items = s.items;
        self.next_id = s.next_id;
        self.number_next = s.number_next;
        self.draft = None;
        self.crop_draft = None;
        self.editing = None;
        self.edit_fresh = false;
        if self.selected.is_some_and(|id| !self.items.iter().any(|i| i.id == id)) {
            self.selected = None;
        }
    }

    pub fn undo(&mut self) -> bool {
        self.finish_edit();
        let Some(prev) = self.undo.pop() else { return false };
        let now = self.snap();
        self.redo.push(now);
        self.restore(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_edit();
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
        if let Some(i) = self.item_mut(id) {
            *i = item;
        }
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

    /// The item under `p`, the topmost.
    pub fn top_hit(&self, p: PtF) -> Option<u32> {
        let tol = self.tolerance();
        self.items.iter().rev().find(|i| i.hit(p, tol)).map(|i| i.id)
    }

    /// The width a new item of the current tool gets.
    pub fn new_width(&self) -> f32 {
        let ix = self.size.min(2);
        match self.tool {
            Tool::Text => TEXT_PX[ix] * self.unit,
            Tool::Number => NUMBER_R[ix] * self.unit,
            Tool::Censor => [8.0, 14.0, 24.0][ix] * self.unit,
            _ => STROKES[ix] * self.unit,
        }
    }

    fn make_item(&mut self, kind: Kind) -> Item {
        let id = self.next_id;
        self.next_id += 1;
        Item { id, kind, color: self.color, width: self.new_width() }
    }

    /// A new item with the current style, not yet in the list (for a draft). Ids come from the document so they stay unique.
    pub fn new_item(&mut self, kind: Kind) -> Item {
        self.make_item(kind)
    }

    /// Puts a finished item on top, as one history step. Returns its id.
    pub fn add(&mut self, item: Item) -> u32 {
        self.push_undo();
        if let Kind::Number { n, .. } = item.kind {
            self.number_next = n.saturating_add(1);
        }
        let id = item.id;
        self.items.push(item);
        id
    }

    /// The next number of a numbered marker.
    pub fn next_number(&self) -> u32 {
        self.number_next.max(1)
    }

    pub fn step_number_next(&mut self, delta: i32) {
        self.number_next = self.number_next.saturating_add_signed(delta).max(1);
    }

    pub fn reset_number(&mut self) {
        self.number_next = 1;
    }

    pub fn set_number_style(&mut self, style: NumberStyle) {
        self.number_style = style;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Number { style: s, .. } if s != style))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Number { style: s, .. }, .. }) = self.item_mut(id) {
                *s = style;
            }
        }
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected else { return false };
        let Some(item) = self.item(id) else {
            return false;
        };
        let deleted_number = match item.kind {
            Kind::Number { n, style, .. } => Some((n, style)),
            _ => None,
        };
        self.finish_edit();
        self.push_undo();
        self.items.retain(|i| i.id != id);
        if let Some((deleted_n, deleted_style)) = deleted_number {
            // Keep step sequences contiguous after deleting an earlier marker.
            for it in &mut self.items {
                if let Kind::Number { n, style, .. } = &mut it.kind
                    && *style == deleted_style
                    && *n > deleted_n
                {
                    *n -= 1;
                }
            }
            if self.number_next > deleted_n {
                self.number_next = (self.number_next - 1).max(1);
            }
        }
        self.selected = None;
        true
    }

    /// Escape: finishes typing, else deselects. True when it did something (false: the snip itself is cancelled).
    pub fn escape(&mut self) -> bool {
        if self.editing.is_some() {
            self.finish_edit();
            return true;
        }
        if self.draft.take().is_some() {
            return true;
        }
        self.selected.take().is_some()
    }

    /// A colour was chosen: it becomes the colour of new items and of the selected one.
    pub fn set_color(&mut self, c: Color) {
        self.color = c;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| i.color != c)
        {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                i.color = c;
            }
        }
    }

    /// A size was chosen: for new items and the selected one.
    pub fn set_size(&mut self, ix: usize) {
        self.size = ix.min(2);
        let Some(id) = self.selected else { return };
        let Some(tool) = self.item(id).map(|i| tool_of(&i.kind)) else { return };
        let saved = self.tool;
        self.tool = tool;
        let w = self.new_width();
        self.tool = saved;
        if self.item(id).is_some_and(|i| (i.width - w).abs() > f32::EPSILON) {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                i.width = w;
                match &mut i.kind {
                    Kind::Text { text, ext, .. } => {
                        *ext = text_extent(text, w);
                    }
                    Kind::Number { label, label_ext, .. } => {
                        *label_ext = if label.is_empty() { (0.0, 0.0) } else { text_extent(label, step_label_font(w)) };
                    }
                    _ => {}
                }
            }
        }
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
        }
    }

    pub fn set_connect_steps(&mut self, on: bool) {
        self.connect_steps = on;
    }

    pub fn toggle_connect_steps(&mut self) {
        self.connect_steps = !self.connect_steps;
    }

    // ---- the text being typed

    /// A text item is made at `at` and typed into.
    pub fn begin_text(&mut self, at: PtF) -> u32 {
        self.finish_edit();
        self.push_undo();
        let item = self.make_item(Kind::Text { at, text: String::new(), ext: (0.0, 0.0) });
        let id = item.id;
        let em = item.width;
        let mut item = item;
        if let Kind::Text { ext, .. } = &mut item.kind {
            *ext = text_extent("", em);
        }
        self.items.push(item);
        self.editing = Some(id);
        self.edit_fresh = true;
        self.selected = Some(id);
        id
    }

    /// An existing text or numbered marker label is typed into again.
    pub fn edit_text(&mut self, id: u32) {
        if self.editing == Some(id) {
            return;
        }
        self.finish_edit();
        if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Text { .. } | Kind::Number { .. })) {
            self.push_undo();
            self.editing = Some(id);
            self.edit_fresh = false;
            self.selected = Some(id);
        }
    }

    fn with_text(&mut self, f: impl FnOnce(&mut String)) -> bool {
        let Some(id) = self.editing else { return false };
        let Some(i) = self.item_mut(id) else { return false };
        let w = i.width;
        match &mut i.kind {
            Kind::Text { text, ext, .. } => {
                f(text);
                *ext = text_extent(text, w);
                true
            }
            Kind::Number { label, label_ext, .. } => {
                f(label);
                *label_ext = if label.is_empty() { (0.0, 0.0) } else { text_extent(label, step_label_font(w)) };
                true
            }
            _ => false,
        }
    }

    pub fn type_text(&mut self, s: &str) -> bool {
        let single_line = self.editing.and_then(|id| self.item(id)).is_some_and(|i| matches!(i.kind, Kind::Number { .. }));
        let clean: String = s.chars().filter(|c| !c.is_control() || (!single_line && *c == '\n')).collect();
        if clean.is_empty() {
            return false;
        }
        self.with_text(|t| t.push_str(&clean))
    }

    pub fn backspace(&mut self) -> bool {
        self.with_text(|t| {
            t.pop();
        })
    }

    /// Ends the typing. A text with nothing in it is dropped (with the history step of its making, when it was made by this edit).
    /// A numbered marker is never dropped when its label is cleared.
    pub fn finish_edit(&mut self) {
        let Some(id) = self.editing.take() else { return };
        if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Number { .. })) {
            if let Some(Item { kind: Kind::Number { label, label_ext, .. }, .. }) = self.item_mut(id)
                && label.trim().is_empty()
            {
                label.clear();
                *label_ext = (0.0, 0.0);
            }
            if let (Some(snap), Some(now)) = (self.undo.last(), self.item(id))
                && snap.items.iter().find(|i| i.id == id) == Some(now)
            {
                self.undo.pop();
            }
            self.edit_fresh = false;
            return;
        }
        let empty = matches!(self.item(id).map(|i| &i.kind), Some(Kind::Text { text, .. }) if text.trim().is_empty());
        if empty {
            self.items.retain(|i| i.id != id);
            if self.selected == Some(id) {
                self.selected = None;
            }
            // (nothing came of the edit: no step to undo)
            self.undo.pop();
        } else if !self.edit_fresh {
            // an edit that changed nothing is not a step either
            if let (Some(snap), Some(now)) = (self.undo.last(), self.item(id))
                && snap.items.iter().find(|i| i.id == id) == Some(now)
            {
                self.undo.pop();
            }
        }
        self.edit_fresh = false;
    }
}

/// The tool whose items are of this kind (a size change picks the width by it).
pub fn tool_of(k: &Kind) -> Tool {
    match k {
        Kind::Arrow { .. } => Tool::Arrow,
        Kind::Line { .. } => Tool::Line,
        Kind::Rect(_) => Tool::Rect,
        Kind::Ellipse(_) => Tool::Ellipse,
        Kind::Text { .. } => Tool::Text,
        Kind::Pencil(_) => Tool::Pencil,
        Kind::Marker(_) => Tool::Marker,
        Kind::Number { .. } => Tool::Number,
        Kind::Censor { .. } => Tool::Censor,
        Kind::Spotlight(_) => Tool::Spotlight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        Doc::new(Rect::new(100, 100, 500, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0))
    }

    fn rect_item(d: &mut Doc, r: FRect) -> u32 {
        d.tool = Tool::Rect;
        let it = d.new_item(Kind::Rect(r));
        d.add(it)
    }

    #[test]
    fn the_tool_letters_are_the_ones_of_the_brief_and_unique() {
        let letters: String = Tool::ALL.iter().map(|t| t.letter()).collect();
        assert_eq!(letters, "SALROTPMNBHCI");
        for t in Tool::ALL {
            assert_eq!(Tool::of_letter(t.letter().to_ascii_lowercase()), Some(t));
        }
        assert_eq!(Tool::of_letter('x'), None);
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
        let it = d.new_item(Kind::Line { a: (150., 150.), b: (350., 150.) });
        let id = d.add(it);
        assert_eq!(d.top_hit((250., 153.)), Some(id));
        assert_eq!(d.top_hit((250., 170.)), None);
        assert_eq!(d.top_hit((380., 150.)), None);
    }

    #[test]
    fn format_step_handles_digits_and_excel_letters() {
        assert_eq!(format_step(1, NumberStyle::Digits), "1");
        assert_eq!(format_step(10, NumberStyle::Digits), "10");
        assert_eq!(format_step(0, NumberStyle::Letters), "A");
        assert_eq!(format_step(1, NumberStyle::Letters), "A");
        assert_eq!(format_step(2, NumberStyle::Letters), "B");
        assert_eq!(format_step(26, NumberStyle::Letters), "Z");
        assert_eq!(format_step(27, NumberStyle::Letters), "AA");
    }

    #[test]
    fn deleting_a_numbered_marker_renumbers_following_steps_and_undo_restores_them() {
        let mut d = doc();
        d.tool = Tool::Number;
        for k in 1..=4 {
            assert_eq!(d.next_number(), k);
            let it = d.new_item(Kind::Number { at: (150. + 40. * k as f32, 150.), n: k, style: d.number_style, label: String::new(), label_ext: (0.0, 0.0) });
            d.add(it);
        }
        assert_eq!(d.next_number(), 5);
        d.selected = Some(d.items[1].id);
        assert!(d.delete_selected());
        let ns: Vec<u32> = d.items.iter().filter_map(|i| if let Kind::Number { n, .. } = i.kind { Some(n) } else { None }).collect();
        assert_eq!(ns, vec![1, 2, 3]);
        assert_eq!(d.next_number(), 4);
        assert!(d.undo());
        let restored: Vec<u32> = d.items.iter().filter_map(|i| if let Kind::Number { n, .. } = i.kind { Some(n) } else { None }).collect();
        assert_eq!(restored, vec![1, 2, 3, 4]);
        assert_eq!(d.next_number(), 5);
    }

    #[test]
    fn number_counter_controls_step_reset_and_switch_style() {
        let mut d = doc();
        assert_eq!(d.next_number(), 1);
        d.step_number_next(-1);
        assert_eq!(d.next_number(), 1, "clamped at 1");
        d.step_number_next(1);
        d.step_number_next(1);
        assert_eq!(d.next_number(), 3);
        d.reset_number();
        assert_eq!(d.next_number(), 1);

        d.tool = Tool::Number;
        let it = d.new_item(Kind::Number { at: (200., 200.), n: 1, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) });
        let id = d.add(it);
        d.selected = Some(id);
        let depth_before = d.undo_depth();
        d.set_number_style(NumberStyle::Letters);
        assert_eq!(d.number_style, NumberStyle::Letters);
        assert_eq!(d.item(id).unwrap().kind, Kind::Number { at: (200., 200.), n: 1, style: NumberStyle::Letters, label: String::new(), label_ext: (0.0, 0.0) });
        assert_eq!(d.undo_depth(), depth_before + 1);
        assert!(d.undo());
        assert_eq!(d.item(id).unwrap().kind, Kind::Number { at: (200., 200.), n: 1, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) });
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
        let Kind::Text { text, ext, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(text, "hix\ny");
        assert!(ext.1 > 2.0 * d.item(id).unwrap().width, "two lines tall");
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
    fn escape_ends_typing_then_the_draft_then_the_selection_and_only_then_is_the_snips() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        d.selected = Some(id);
        assert!(d.escape(), "deselects");
        assert!(!d.escape(), "nothing left: the snip is cancelled");
        d.begin_text((150., 150.));
        d.type_text("a");
        assert!(d.escape(), "finishes the typing");
        assert!(d.editing.is_none());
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
        let a = Item { id: 1, kind: Kind::Arrow { a: (0., 0.), b: (10., 0.) }, color: Color(0, 0, 0), width: 3. };
        assert_eq!(a.grips().len(), 2);
        let moved = a.with_grip(Grip::End, (10., 4.), true);
        let Kind::Arrow { b, .. } = moved.kind else { panic!() };
        assert!((b.1).abs() < 1e-3, "Shift: a step of 45 degrees, here the horizontal");
        let r = Item { id: 2, kind: Kind::Rect(FRect { l: 0., t: 0., r: 10., b: 10. }), color: Color(0, 0, 0), width: 3. };
        assert_eq!(r.grips().len(), 8);
        let t = Item { id: 3, kind: Kind::Number { at: (0., 0.), n: 1, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) }, color: Color(0, 0, 0), width: 3. };
        assert!(t.grips().is_empty());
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
        let it = d.new_item(Kind::Number { at: (200., 200.), n: 1, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) });
        let id = d.add(it);
        assert!(step_label_pill((200., 200.), 15.0, "", (0.0, 0.0), false).is_none());
        assert!(step_label_pill((200., 200.), 15.0, "", (0.0, 0.0), true).is_some());

        // edit label: single-line, backspace works, one undo step
        d.edit_text(id);
        assert_eq!(d.editing, Some(id));
        assert!(d.type_text("Click\nHere!"));
        assert!(d.backspace());
        d.finish_edit();
        assert!(d.editing.is_none());
        let Kind::Number { label, label_ext, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(label, "ClickHere");
        assert!(label_ext.0 > 0.0 && label_ext.1 > 0.0);

        // bounds and hit cover the pill area
        let it = d.item(id).unwrap();
        let b = it.bounds();
        assert!(b.r > 200. + it.width + 10.0, "bounds extend across pill: {b:?}");
        assert!(it.hit((b.r - 4.0, 200.), 0.0), "pill right side is hit");
        assert!(!it.hit((b.r + 20.0, 200.), 2.0), "far outside pill is not hit");

        // moved preserves label and label_ext
        let moved = it.moved((10.0, -5.0));
        let Kind::Number { at, label: ml, label_ext: me, .. } = &moved.kind else { panic!() };
        assert_eq!(*at, (210., 195.));
        assert_eq!(ml, "ClickHere");
        assert_eq!(*me, *label_ext);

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
        let Kind::Number { label, label_ext, .. } = &d.item(id).expect("marker kept").kind else { panic!() };
        assert!(label.is_empty());
        assert_eq!(*label_ext, (0.0, 0.0));
    }

    #[test]
    fn step_connectors_sort_by_number_trim_to_edges_and_skip_overlapping() {
        let mk = |id, at, n, width, color| Item { id, kind: Kind::Number { at, n, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) }, color, width };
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
        let labeled = Kind::Number { at: (100.0, 100.0), n: 1, style: NumberStyle::Digits, label: "Open".into(), label_ext: (40.0, 16.0) };
        let plain = Kind::Number { at: (300.0, 100.0), n: 2, style: NumberStyle::Digits, label: String::new(), label_ext: (0.0, 0.0) };
        let mk = |id, kind| Item { id, kind, color: Color(255, 0, 0), width: 15.0 };
        let pill = step_label_pill((100.0, 100.0), 15.0, "Open", (40.0, 16.0), false).unwrap();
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
}
