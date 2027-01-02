//! The shapes of the picker and what each looks like at a given size, pure: plain geometry in the box's own upright coordinates,
//! from its top-left corner. Screen, file, picking, patterns, the text's place and the picker's drawings all read it from here
//! (through `boxed.rs`), so a shape is defined once.
//!
//! The forms and their proportions are the PowerPoint presets of ECMA-376. Most formulas are ported from the author's own earlier
//! table, which the tests compare with; diamond, parallelogram, stadium, can, document and folded corner are written from the
//! presets. A shape is a function of its size, not a picture stretched to it: arrow heads and corners keep their form.

use std::f32::consts::{PI, TAU};

use super::model::{FRect, PtF};

/// What a shape, and a call-out's tail or leader, is made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    /// Closed outlines, drawn and filled by the nonzero rule (the first point is not repeated); the main one comes first.
    pub rings: Vec<Vec<PtF>>,
    /// Open lines: drawn like the border, never filled.
    pub lines: Vec<Vec<PtF>>,
    /// A call-out's outline without its tail; `None`: the rings are the body.
    pub body: Option<Vec<PtF>>,
    /// Where text stands.
    pub text: FRect,
    /// Off for a call-out without a border: its rings are filled but not drawn.
    pub border: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Form {
    #[default]
    Rect,
    Ellipse,
    Snip1,
    Snip2,
    SnipDiag,
    SnipRound,
    Round1,
    Round2,
    RoundDiag,
    Triangle,
    RightTriangle,
    Parallelogram,
    Trapezoid,
    Diamond,
    Pentagon,
    Hexagon,
    Heptagon,
    Octagon,
    Decagon,
    Dodecagon,
    Pie,
    Chord,
    Teardrop,
    Frame,
    HalfFrame,
    LShape,
    DiagStripe,
    Cross,
    Plaque,
    Can,
    Cube,
    Bevel,
    RightArrow,
    LeftArrow,
    UpArrow,
    DownArrow,
    LeftRightArrow,
    UpDownArrow,
    QuadArrow,
    LeftRightUpArrow,
    BentArrow,
    UTurnArrow,
    LeftUpArrow,
    BentUpArrow,
    CurvedRight,
    CurvedLeft,
    CurvedUp,
    CurvedDown,
    StripedArrow,
    NotchedArrow,
    HomePlate,
    Chevron,
    CircularArrow,
    RightArrowBox,
    LeftArrowBox,
    UpArrowBox,
    DownArrowBox,
    LeftRightArrowBox,
    QuadArrowBox,
    Predefined,
    InternalStorage,
    Document,
    Multidocument,
    Stadium,
    ManualInput,
    ManualOperation,
    OffPage,
    Card,
    Tape,
    SummingJunction,
    OrJunction,
    Collate,
    Sort,
    Merge,
    StoredData,
    Delay,
    SequentialStorage,
    DirectStorage,
    Display,
    BubbleRect,
    BubbleRound,
    BubbleOval,
    BubbleCloud,
    Callout1,
    Callout2,
    Callout3,
    AccentCallout1,
    AccentCallout2,
    AccentCallout3,
    BareCallout1,
    BareCallout2,
    BareCallout3,
    BoxAccentCallout1,
    BoxAccentCallout2,
    BoxAccentCallout3,
    FoldedCorner,
}

/// A line call-out's leader: how many segments, whether its box has a border, whether a bar stands beside it.
struct Leader {
    segments: u8,
    border: bool,
    bar: bool,
}

impl Form {
    fn leader(self) -> Option<Leader> {
        use Form::*;
        let (segments, border, bar) = match self {
            Callout1 => (1, true, false),
            Callout2 => (2, true, false),
            Callout3 => (3, true, false),
            AccentCallout1 => (1, false, true),
            AccentCallout2 => (2, false, true),
            AccentCallout3 => (3, false, true),
            BareCallout1 => (1, false, false),
            BareCallout2 => (2, false, false),
            BareCallout3 => (3, false, false),
            BoxAccentCallout1 => (1, true, true),
            BoxAccentCallout2 => (2, true, true),
            BoxAccentCallout3 => (3, true, true),
            _ => return None,
        };
        Some(Leader { segments, border, bar })
    }

    pub fn is_bubble(self) -> bool {
        matches!(self, Form::BubbleRect | Form::BubbleRound | Form::BubbleOval | Form::BubbleCloud)
    }

    /// Whether it has a tip that points somewhere.
    pub fn is_callout(self) -> bool {
        self.is_bubble() || self.leader().is_some()
    }

    /// Where a new call-out may put its tip, from the box's corner, the best first: a bubble below its left third, else above,
    /// right or left; a line call-out beside its box at the lower left, else at another corner.
    pub fn default_tips(self, w: f32, h: f32) -> [PtF; 4] {
        if self.is_bubble() {
            [(w * 0.29167, h * 1.125), (w * 0.29167, -h * 0.125), (w * 1.125, h * 0.7), (-w * 0.125, h * 0.7)]
        } else {
            [(-w * 0.38333, h * 1.125), (w * 1.38333, h * 1.125), (-w * 0.38333, -h * 0.125), (w * 1.38333, -h * 0.125)]
        }
    }
}

// ---- the picker

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    Basic,
    Arrows,
    Flowchart,
    Callouts,
}

impl Heading {
    pub const ALL: [Heading; 4] = [Heading::Basic, Heading::Arrows, Heading::Flowchart, Heading::Callouts];
}

/// One entry of the picker. Several may share a form (a Decision is a diamond).
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its name for `text.rs` and the test steps.
    pub id: &'static str,
    pub heading: Heading,
    pub form: Form,
    /// Starts with large corners.
    pub rounded: bool,
}

const fn entry(heading: Heading, id: &'static str, form: Form) -> Entry {
    Entry { id, heading, form, rounded: false }
}

const fn rounded(heading: Heading, id: &'static str) -> Entry {
    Entry { id, heading, form: Form::Rect, rounded: true }
}

macro_rules! entries {
    ($($heading:ident: $($id:literal $form:ident),+;)+) => {
        [$($(entry(Heading::$heading, $id, Form::$form)),+),+]
    };
}

/// All entries, in the picker's order.
pub static ENTRIES: [Entry; 105] = {
    let mut all = entries! {
        Basic: "rect" Rect, "roundrect" Rect, "oval" Ellipse, "snip1" Snip1, "snip2" Snip2, "snipdiag" SnipDiag, "sniproundrect" SnipRound,
            "round1" Round1, "round2" Round2, "rounddiag" RoundDiag, "triangle" Triangle, "righttriangle" RightTriangle,
            "parallelogram" Parallelogram, "trapezoid" Trapezoid, "diamond" Diamond, "pentagon" Pentagon, "hexagon" Hexagon,
            "heptagon" Heptagon, "octagon" Octagon, "decagon" Decagon, "dodecagon" Dodecagon, "pie" Pie, "chord" Chord,
            "teardrop" Teardrop, "frame" Frame, "halfframe" HalfFrame, "lshape" LShape, "diagstripe" DiagStripe, "cross" Cross,
            "plaque" Plaque, "can" Can, "cube" Cube, "bevel" Bevel;
        Arrows: "rightarrow" RightArrow, "leftarrow" LeftArrow, "uparrow" UpArrow, "downarrow" DownArrow,
            "leftrightarrow" LeftRightArrow, "updownarrow" UpDownArrow, "quadarrow" QuadArrow, "leftrightuparrow" LeftRightUpArrow,
            "bentarrow" BentArrow, "uturnarrow" UTurnArrow, "leftuparrow" LeftUpArrow, "bentuparrow" BentUpArrow,
            "curvedright" CurvedRight, "curvedleft" CurvedLeft, "curvedup" CurvedUp, "curveddown" CurvedDown,
            "stripedarrow" StripedArrow, "notchedarrow" NotchedArrow, "homeplate" HomePlate, "chevron" Chevron,
            "circulararrow" CircularArrow, "rightarrowbox" RightArrowBox, "leftarrowbox" LeftArrowBox, "uparrowbox" UpArrowBox,
            "downarrowbox" DownArrowBox, "leftrightarrowbox" LeftRightArrowBox, "quadarrowbox" QuadArrowBox;
        Flowchart: "process" Rect, "alternateProcess" Rect, "decision" Diamond, "data" Parallelogram, "predefined" Predefined,
            "internalstorage" InternalStorage, "document" Document, "multidocument" Multidocument, "terminator" Stadium,
            "preparation" Hexagon, "manualinput" ManualInput, "manualoperation" ManualOperation, "connector" Ellipse,
            "offpage" OffPage, "card" Card, "tape" Tape, "summingjunction" SummingJunction, "orjunction" OrJunction,
            "collate" Collate, "sort" Sort, "extract" Triangle, "merge" Merge, "storeddata" StoredData, "delay" Delay,
            "sequentialstorage" SequentialStorage, "magneticDisk" Can, "directstorage" DirectStorage, "display" Display;
        Callouts: "bubblerect" BubbleRect, "bubbleround" BubbleRound, "bubbleoval" BubbleOval, "bubblecloud" BubbleCloud,
            "callout1" Callout1, "callout2" Callout2, "callout3" Callout3, "accentcallout1" AccentCallout1,
            "accentcallout2" AccentCallout2, "accentcallout3" AccentCallout3, "barecallout1" BareCallout1,
            "barecallout2" BareCallout2, "barecallout3" BareCallout3, "boxaccentcallout1" BoxAccentCallout1,
            "boxaccentcallout2" BoxAccentCallout2, "boxaccentcallout3" BoxAccentCallout3, "foldedCorner" FoldedCorner;
    };
    // (the two that start rounded)
    all[1] = rounded(Heading::Basic, "roundrect");
    all[61] = rounded(Heading::Flowchart, "alternateProcess");
    all
};

/// The shape the tool draws before one was chosen.
pub fn first_entry() -> &'static Entry {
    &ENTRIES[10]
}

pub fn entry_named(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

// ---- drawing

/// How far a sampled curve may leave the true one, pixels.
const NEAR: f32 = 0.25;

/// How many straight pieces an arc of `sweep` radians with the larger radius `radius` takes.
fn pieces(radius: f32, sweep: f32) -> usize {
    let step = 2.0 * (1.0 - NEAR / radius.max(NEAR)).clamp(-1.0, 1.0).acos();
    ((sweep.abs() / step.max(0.005)).ceil() as usize).clamp(2, 720)
}

/// Builds rings. `arc` is the `arcTo` of ECMA-376: it starts at the current point, its angles in degrees as seen.
#[derive(Default)]
struct Pen {
    rings: Vec<Vec<PtF>>,
}

impl Pen {
    fn at(x: f32, y: f32) -> Pen {
        Pen::default().start(x, y)
    }

    fn start(mut self, x: f32, y: f32) -> Pen {
        self.rings.push(vec![(x, y)]);
        self
    }

    fn here(&self) -> PtF {
        self.rings.last().and_then(|r| r.last()).copied().unwrap_or_default()
    }

    fn push(&mut self, p: PtF) {
        if let Some(r) = self.rings.last_mut() {
            r.push(p);
        }
    }

    fn line(mut self, points: &[PtF]) -> Pen {
        for &p in points {
            self.push(p);
        }
        self
    }

    fn quad(mut self, c: PtF, to: PtF) -> Pen {
        let from = self.here();
        let off = (from.0 - 2.0 * c.0 + to.0).hypot(from.1 - 2.0 * c.1 + to.1);
        let n = (off / (4.0 * NEAR)).sqrt().ceil().clamp(1.0, 96.0) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.push((u * u * from.0 + 2.0 * u * t * c.0 + t * t * to.0, u * u * from.1 + 2.0 * u * t * c.1 + t * t * to.1));
        }
        self
    }

    fn cubic(mut self, a: PtF, b: PtF, to: PtF) -> Pen {
        let from = self.here();
        let off = |p: PtF, q: PtF, r: PtF| (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1);
        let n = (0.75 * off(from, a, b).max(off(a, b, to)) / NEAR).sqrt().ceil().clamp(1.0, 96.0) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let on = |p: f32, q: f32, r: f32, s: f32| u * u * u * p + 3.0 * u * u * t * q + 3.0 * u * t * t * r + t * t * t * s;
            self.push((on(from.0, a.0, b.0, to.0), on(from.1, a.1, b.1, to.1)));
        }
        self
    }

    fn arc(self, wr: f32, hr: f32, start: f32, sweep: f32) -> Pen {
        self.arc_stretched(wr, hr, start, sweep, (1.0, 1.0))
    }

    /// An arc defined on a grid that is then stretched by `by`: the angles are the ones seen on the grid.
    fn arc_stretched(mut self, wr: f32, hr: f32, start: f32, sweep: f32, stretch: PtF) -> Pen {
        if wr <= 0.0 || hr <= 0.0 {
            return self;
        }
        let (start, sweep) = (start.to_radians(), sweep.to_radians());
        // (the angle is the one seen; the ellipse's parameter is another where it is not a circle)
        let parameter = |a: f32| (wr * a.sin()).atan2(hr * a.cos());
        let from = parameter(start);
        let mut by = parameter(start + sweep) - from;
        while by - sweep > PI {
            by -= TAU;
        }
        while sweep - by > PI {
            by += TAU;
        }
        let here = self.here();
        let (rx, ry) = (wr * stretch.0, hr * stretch.1);
        let c = (here.0 - rx * from.cos(), here.1 - ry * from.sin());
        let n = pieces(rx.max(ry), by);
        for i in 1..=n {
            let t = from + by * i as f32 / n as f32;
            self.push((c.0 + rx * t.cos(), c.1 + ry * t.sin()));
        }
        self
    }

    /// The one ring, without points said twice.
    fn ring(mut self) -> Vec<PtF> {
        tidy(self.rings.swap_remove(0))
    }
}

/// Without points that stand on their neighbour, the last on the first included.
fn tidy(mut v: Vec<PtF>) -> Vec<PtF> {
    let same = |a: PtF, b: PtF| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
    v.dedup_by(|a, b| same(*a, *b));
    while v.len() > 2 && same(v[0], v[v.len() - 1]) {
        v.pop();
    }
    v
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> Vec<PtF> {
    vec![(l, t), (r, t), (r, b), (l, b)]
}

fn solid(rings: Vec<Vec<PtF>>, text: [f32; 4]) -> Geometry {
    Geometry { rings, lines: Vec::new(), body: None, text: FRect { l: text[0], t: text[1], r: text[2], b: text[3] }, border: true }
}

fn one(ring: impl Into<Vec<PtF>>, text: [f32; 4]) -> Geometry {
    solid(vec![ring.into()], text)
}

fn with(mut g: Geometry, lines: Vec<Vec<PtF>>) -> Geometry {
    g.lines = lines;
    g
}

fn oval(w: f32, h: f32) -> Vec<PtF> {
    Pen::at(0.0, h / 2.0).arc(w / 2.0, h / 2.0, 180.0, 360.0).ring()
}

/// The box inside an ellipse.
fn in_oval(w: f32, h: f32) -> [f32; 4] {
    let (dx, dy) = (w / 2.0 * std::f32::consts::FRAC_1_SQRT_2, h / 2.0 * std::f32::consts::FRAC_1_SQRT_2);
    [w / 2.0 - dx, h / 2.0 - dy, w / 2.0 + dx, h / 2.0 + dy]
}

/// The variants: the geometry is mirrored or turned over its diagonal, the text never is.
fn map(mut g: Geometry, f: impl Fn(PtF) -> PtF) -> Geometry {
    for ring in g.rings.iter_mut().chain(g.lines.iter_mut()).chain(g.body.iter_mut()) {
        for p in ring {
            *p = f(*p);
        }
    }
    let (a, b) = (f((g.text.l, g.text.t)), f((g.text.r, g.text.b)));
    g.text = FRect::from_pts(a, b);
    g
}

fn flip_x(def: fn(f32, f32) -> Geometry, w: f32, h: f32) -> Geometry {
    map(def(w, h), |(x, y)| (w - x, y))
}

fn flip_y(def: impl Fn(f32, f32) -> Geometry, w: f32, h: f32) -> Geometry {
    map(def(w, h), |(x, y)| (x, h - y))
}

fn swap(def: fn(f32, f32) -> Geometry, w: f32, h: f32) -> Geometry {
    map(def(h, w), |(x, y)| (y, x))
}

/// The shape `form` in a box of `w` by `h`; `tip` (from the box's corner) is a call-out's. A rectangle's rounded corners are
/// not here: their radius is the item's, see `boxed.rs`.
pub fn form(form: Form, w: f32, h: f32, tip: Option<PtF>) -> Geometry {
    use Form::*;
    // (no division by nothing, and no number that is none)
    let size = |v: f32| if v.is_finite() { v.clamp(1.0, 1e6) } else { 1.0 };
    let (w, h) = (size(w), size(h));
    let tip = tip.filter(|p| p.0.is_finite() && p.1.is_finite());
    let s = w.min(h);
    let whole = [0.0, 0.0, w, h];
    if let Some(leader) = form.leader() {
        return line_callout(leader, w, h, tip);
    }
    match form {
        Rect => one(rect(0.0, 0.0, w, h), whole),
        Ellipse => one(oval(w, h), in_oval(w, h)),
        Snip1 => {
            let c = s * 0.16667;
            one([(0.0, 0.0), (w - c, 0.0), (w, c), (w, h), (0.0, h)], [0.0, c / 2.0, w - c / 2.0, h])
        }
        Snip2 => {
            let c = s * 0.16667;
            one([(c, 0.0), (w - c, 0.0), (w, c), (w, h), (0.0, h), (0.0, c)], [c / 2.0, c / 2.0, w - c / 2.0, h])
        }
        SnipDiag => {
            let c = s * 0.16667;
            one([(0.0, 0.0), (w - c, 0.0), (w, c), (w, h), (c, h), (0.0, h - c)], [c / 2.0, c / 2.0, w - c / 2.0, h - c / 2.0])
        }
        SnipRound => {
            let c = s * 0.16667;
            let ring = Pen::at(c, 0.0).line(&[(w - c, 0.0), (w, c), (w, h), (0.0, h), (0.0, c)]).arc(c, c, 180.0, 90.0).ring();
            one(ring, [c * 0.29, c * 0.29, w - c / 2.0, h])
        }
        Round1 => {
            let c = s * 0.16667;
            let ring = Pen::at(0.0, 0.0).line(&[(w - c, 0.0)]).arc(c, c, 270.0, 90.0).line(&[(w, h), (0.0, h)]).ring();
            one(ring, [0.0, 0.0, w - c * 0.29, h])
        }
        Round2 => {
            let c = s * 0.16667;
            let ring = Pen::at(c, 0.0).line(&[(w - c, 0.0)]).arc(c, c, 270.0, 90.0).line(&[(w, h), (0.0, h), (0.0, c)]).arc(c, c, 180.0, 90.0).ring();
            one(ring, [c * 0.29, c * 0.29, w - c * 0.29, h])
        }
        RoundDiag => {
            let c = s * 0.16667;
            let ring = Pen::at(c, 0.0).line(&[(w, 0.0), (w, h - c)]).arc(c, c, 0.0, 90.0).line(&[(0.0, h), (0.0, c)]).arc(c, c, 180.0, 90.0).ring();
            one(ring, [c * 0.29, c * 0.29, w - c * 0.29, h - c * 0.29])
        }
        Triangle => one([(0.0, h), (w / 2.0, 0.0), (w, h)], [w / 4.0, h / 2.0, w * 0.75, h]),
        RightTriangle => one([(0.0, h), (0.0, 0.0), (w, h)], [w / 12.0, h * 7.0 / 12.0, w * 7.0 / 12.0, h * 11.0 / 12.0]),
        Parallelogram => {
            // (the preset's 25 % of the shorter side, and its text box)
            let x = s * 0.25;
            let part = (1.0 + 5.0 * 0.25 * s / w) / 12.0;
            one([(0.0, h), (x, 0.0), (w, 0.0), (w - x, h)], [w * part, h * part, w * (1.0 - part), h * (1.0 - part)])
        }
        Trapezoid => {
            let m = 0.5 * w / s;
            let a = 0.25f32.min(m);
            let (x, il) = (s * a, w / 3.0 * a / m);
            one([(0.0, h), (x, 0.0), (w - x, 0.0), (w, h)], [il, h / 3.0 * a / m, w - il, h])
        }
        Diamond => one([(0.0, h / 2.0), (w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h)], [w / 4.0, h / 4.0, w * 0.75, h * 0.75]),
        Pentagon => {
            let (sw, sh, x) = (w / 2.0 * 1.05146, h / 2.0 * 1.10557, w / 2.0);
            let (dx1, dx2) = (sw * 18f32.to_radians().cos(), sw * 306f32.to_radians().cos());
            let (y1, y2) = (sh - sh * 18f32.to_radians().sin(), sh - sh * 306f32.to_radians().sin());
            one([(x - dx1, y1), (x, 0.0), (x + dx1, y1), (x + dx2, y2), (x - dx2, y2)], [x - dx2, y1 * dx2 / dx1, x + dx2, y2])
        }
        Hexagon => {
            let x = (s * 0.25).min(w / 2.0);
            let ring = [(0.0, h / 2.0), (x, 0.0), (w - x, 0.0), (w, h / 2.0), (w - x, h), (x, h)];
            one(ring, [w / 8.0 + x / 4.0, h / 8.0, w - w / 8.0 - x / 4.0, h - h / 8.0])
        }
        Heptagon => {
            let (sw, sh, x) = (w / 2.0 * 1.02572, h / 2.0 * 1.0521, w / 2.0);
            let (a, b, c) = (sw * 0.97493, sw * 0.78183, sw * 0.43388);
            let (y1, y2, y3) = (sh - sh * 0.62349, sh + sh * 0.22252, sh + sh * 0.90097);
            let ring = [(x - a, y2), (x - b, y1), (x, 0.0), (x + b, y1), (x + a, y2), (x + c, y3), (x - c, y3)];
            one(ring, [x - b, y1, x + b, h - y1])
        }
        Octagon => {
            let c = s * 0.29289;
            let ring = [(0.0, c), (c, 0.0), (w - c, 0.0), (w, c), (w, h - c), (w - c, h), (c, h), (0.0, h - c)];
            one(ring, [c / 2.0, c / 2.0, w - c / 2.0, h - c / 2.0])
        }
        Decagon => {
            let (sh, x, y) = (h / 2.0 * 1.05146, w / 2.0, h / 2.0);
            let (a, b) = (w / 2.0 * 36f32.to_radians().cos(), w / 2.0 * 72f32.to_radians().cos());
            let (c, e) = (sh * 72f32.to_radians().sin(), sh * 36f32.to_radians().sin());
            let ring = [(0.0, y), (x - a, y - e), (x - b, y - c), (x + b, y - c), (x + a, y - e), (w, y), (x + a, y + e), (x + b, y + c), (x - b, y + c), (x - a, y + e)];
            one(ring, [x - a, y - e, x + a, y + e])
        }
        Dodecagon => {
            let (x, y) = (|v: f32| w * v / 21600.0, |v: f32| h * v / 21600.0);
            let (a, b, c, e) = (2894.0, 7906.0, 13694.0, 18706.0);
            let ring = [(0.0, y(b)), (x(a), y(a)), (x(b), 0.0), (x(c), 0.0), (x(e), y(a)), (w, y(b)), (w, y(c)), (x(e), y(e)), (x(c), h), (x(b), h), (x(a), y(e)), (0.0, y(c))];
            one(ring, [x(a), y(a), x(e), y(e)])
        }
        Pie => one(Pen::at(w, h / 2.0).arc(w / 2.0, h / 2.0, 0.0, 270.0).line(&[(w / 2.0, h / 2.0)]).ring(), in_oval(w, h)),
        Chord => {
            let t = (w * 45f32.to_radians().sin()).atan2(h * 45f32.to_radians().cos());
            let from = (w / 2.0 + w / 2.0 * t.cos(), h / 2.0 + h / 2.0 * t.sin());
            one(Pen::at(from.0, from.1).arc(w / 2.0, h / 2.0, 45.0, 225.0).ring(), in_oval(w, h))
        }
        Teardrop => {
            let ring = Pen::at(0.0, h / 2.0).arc(w / 2.0, h / 2.0, 180.0, 90.0).quad((w * 0.75, 0.0), (w, 0.0)).quad((w, h / 4.0), (w, h / 2.0));
            one(ring.arc(w / 2.0, h / 2.0, 0.0, 180.0).ring(), in_oval(w, h))
        }
        Frame => {
            let c = s * 0.125;
            // (the hole goes the other way round)
            solid(vec![rect(0.0, 0.0, w, h), vec![(c, c), (c, h - c), (w - c, h - c), (w - c, c)]], [c, c, w - c, h - c])
        }
        HalfFrame => {
            let x1 = s / 3.0;
            let y1 = (s / 3.0).min(h - h * x1 / w);
            one([(0.0, 0.0), (w, 0.0), (w - y1 * w / h, y1), (x1, y1), (x1, h - x1 * h / w), (0.0, h)], whole)
        }
        LShape => {
            let c = s * 0.5;
            let y = h - c;
            let text = [0.0, if w > h { y } else { 0.0 }, if w > h { w } else { c }, h];
            one([(0.0, 0.0), (c, 0.0), (c, y), (w, y), (w, h), (0.0, h)], text)
        }
        DiagStripe => one([(0.0, h / 2.0), (w / 2.0, 0.0), (w, 0.0), (0.0, h)], [0.0, 0.0, w * 0.75, h * 0.75]),
        Cross => {
            let c = s * 0.25;
            let (x, y) = (w - c, h - c);
            let ring = [(0.0, c), (c, c), (c, 0.0), (x, 0.0), (x, c), (w, c), (w, y), (x, y), (x, h), (c, h), (c, y), (0.0, y)];
            one(ring, if w > h { [0.0, c, w, y] } else { [c, 0.0, x, h] })
        }
        Plaque => {
            let c = s * 0.16667;
            let i = c * std::f32::consts::FRAC_1_SQRT_2;
            let ring = Pen::at(0.0, c).arc(c, c, 90.0, -90.0).line(&[(w - c, 0.0)]).arc(c, c, 180.0, -90.0).line(&[(w, h - c)]).arc(c, c, 270.0, -90.0);
            one(ring.line(&[(c, h)]).arc(c, c, 0.0, -90.0).ring(), [i, i, w - i, h - i])
        }
        Can => {
            // (the preset's quarter of the shorter side: the lid is half of that high above and below its middle)
            let r = (s * 0.25).min(h / 2.0) / 2.0;
            let ring = Pen::at(0.0, r).arc(w / 2.0, r, 180.0, 180.0).line(&[(w, h - r)]).arc(w / 2.0, r, 0.0, 180.0).ring();
            let lid = Pen::at(w, r).arc(w / 2.0, r, 0.0, 180.0).ring();
            with(one(ring, [0.0, 2.0 * r, w, h - r]), vec![lid])
        }
        Cube => {
            let c = s * 0.25;
            let x = w - c;
            let ring = [(0.0, c), (c, 0.0), (w, 0.0), (w, h - c), (x, h), (0.0, h)];
            with(one(ring, [0.0, c, x, h]), vec![vec![(0.0, c), (x, c), (w, 0.0)], vec![(x, c), (x, h)]])
        }
        Bevel => {
            let c = s * 0.125;
            let (x, y) = (w - c, h - c);
            let lines = vec![vec![(c, c), (x, c), (x, y), (c, y), (c, c)], vec![(0.0, 0.0), (c, c)], vec![(0.0, h), (c, y)], vec![(w, 0.0), (x, c)], vec![(w, h), (x, y)]];
            with(one(rect(0.0, 0.0, w, h), [c, c, x, y]), lines)
        }
        RightArrow => right_arrow(w, h),
        LeftArrow => flip_x(right_arrow, w, h),
        UpArrow => flip_y(|w, h| swap(right_arrow, w, h), w, h),
        DownArrow => swap(right_arrow, w, h),
        LeftRightArrow => left_right_arrow(w, h),
        UpDownArrow => swap(left_right_arrow, w, h),
        QuadArrow => {
            let (c, a, b, x, y) = (s * 0.225, s * 0.225, s * 0.1125, w / 2.0, h / 2.0);
            let ring = [
                (0.0, y), (c, y - a), (c, y - b), (x - b, y - b), (x - b, c), (x - a, c), (x, 0.0), (x + a, c), (x + b, c), (x + b, y - b), (w - c, y - b), (w - c, y - a),
                (w, y), (w - c, y + a), (w - c, y + b), (x + b, y + b), (x + b, h - c), (x + a, h - c), (x, h), (x - a, h - c), (x - b, h - c), (x - b, y + b), (c, y + b), (c, y + a),
            ];
            one(ring, [b * c / a, y - b, w - b * c / a, y + b])
        }
        LeftRightUpArrow => {
            let (c, a, b, x) = (s * 0.25, s * 0.25, s * 0.125, w / 2.0);
            let (y4, y2) = (h - a, h - 2.0 * a);
            let ring = [
                (0.0, y4), (c, y2), (c, y4 - b), (x - b, y4 - b), (x - b, c), (x - a, c), (x, 0.0), (x + a, c), (x + b, c), (x + b, y4 - b), (w - c, y4 - b), (w - c, y2),
                (w, y4), (w - c, h), (w - c, y4 + b), (c, y4 + b), (c, h),
            ];
            one(ring, [b * c / a, y4 - b, w - b * c / a, y4 + b])
        }
        BentArrow => {
            let (th, aw, ah) = (s * 0.25, s * 0.25, s * 0.25);
            let dh = aw - th / 2.0;
            let bd = (s * 0.4375).min(w - ah).min(h - dh);
            let (bd2, x) = ((bd - th).max(0.0), w - ah);
            let ring = Pen::at(0.0, h).line(&[(0.0, dh + bd)]).arc(bd, bd, 180.0, 90.0);
            let ring = ring.line(&[(x, dh), (x, 0.0), (w, aw), (x, dh + th + dh), (x, dh + th), (th + bd2, dh + th)]).arc(bd2, bd2, 270.0, -90.0).line(&[(th, h)]);
            one(ring.ring(), whole)
        }
        UTurnArrow => {
            let (th, aw) = (s * 0.25, s * 0.25);
            let dh = aw - th / 2.0;
            let y5 = h * 0.75;
            let (y4, x9) = (y5 - s * 0.25, w - dh);
            let bd = (s * 0.4375).min(x9 / 2.0).min(y4).max(0.0);
            let bd2 = (bd - th).max(0.0);
            let x8 = w - aw;
            let x6 = x8 - aw;
            let x7 = x6 + dh;
            let ring = Pen::at(0.0, h).line(&[(0.0, bd)]).arc(bd, bd, 180.0, 90.0).line(&[(x9 - bd, 0.0)]).arc(bd, bd, 270.0, 90.0);
            let ring = ring.line(&[(x9, y4), (w, y4), (x8, y5), (x6, y4), (x7, y4), (x7, th + bd2)]).arc(bd2, bd2, 0.0, -90.0).line(&[(th + bd2, th)]);
            one(ring.arc(bd2, bd2, 270.0, -90.0).line(&[(th, h)]).ring(), whole)
        }
        LeftUpArrow => {
            let (c, b) = (s * 0.25, s * 0.125);
            let (x2, y2, x4, y4) = (w - 2.0 * c, h - 2.0 * c, w - c, h - c);
            let ring = [(0.0, y4), (c, y2), (c, y4 - b), (x4 - b, y4 - b), (x4 - b, c), (x2, c), (x4, 0.0), (w, c), (x4 + b, c), (x4 + b, y4 + b), (c, y4 + b), (c, h)];
            one(ring, [b, y4 - b, x4, y4 + b])
        }
        BentUpArrow => {
            let (c, b) = (s * 0.25, s * 0.125);
            let (x3, y2) = (w - c, h - c);
            let ring = [(0.0, y2), (x3 - b, y2), (x3 - b, c), (w - 2.0 * c, c), (x3, 0.0), (w, c), (x3 + b, c), (x3 + b, h), (0.0, h)];
            one(ring, [0.0, y2, x3 + b, h])
        }
        CurvedRight => curved_right(w, h),
        CurvedLeft => flip_x(curved_right, w, h),
        CurvedUp => flip_y(|w, h| swap(curved_right, w, h), w, h),
        CurvedDown => swap(curved_right, w, h),
        StripedArrow => {
            let dx = s * 0.5f32.min(0.84375 * w / s);
            let (x4, x5, y) = (s * 5.0 / 32.0, w - dx, h / 4.0);
            let shaft = vec![(x4, y), (x5, y), (x5, 0.0), (w, h / 2.0), (x5, h), (x5, h - y), (x4, h - y)];
            let stripes = [rect(0.0, y, s / 32.0, h - y), rect(s / 16.0, y, s / 8.0, h - y)];
            solid(std::iter::once(shaft).chain(stripes).collect(), [x4, y, w - y * dx / (h / 2.0), h - y])
        }
        NotchedArrow => {
            let dx = (s * 0.5).min(w);
            let (x, y) = (w - dx, h / 4.0);
            let n = y * dx / (h / 2.0);
            one([(0.0, y), (x, y), (x, 0.0), (w, h / 2.0), (x, h), (x, h - y), (0.0, h - y), (n, h / 2.0)], [n, y, w - n, h - y])
        }
        HomePlate => {
            let x = w - (s * 0.5).min(w);
            one([(0.0, 0.0), (x, 0.0), (w, h / 2.0), (x, h), (0.0, h)], [0.0, 0.0, (x + w) / 2.0, h])
        }
        Chevron => {
            let x1 = (s * 0.5).min(w);
            let x2 = w - x1;
            let wide = x2 > x1;
            let text = [if wide { x1 } else { 0.0 }, 0.0, if wide { x2 } else { w }, h];
            one([(0.0, 0.0), (x2, 0.0), (w, h / 2.0), (x2, h), (0.0, h), (x1, h / 2.0)], text)
        }
        CircularArrow => circular_arrow(w, h),
        RightArrowBox => right_arrow_box(w, h),
        LeftArrowBox => flip_x(right_arrow_box, w, h),
        UpArrowBox => flip_y(|w, h| swap(right_arrow_box, w, h), w, h),
        DownArrowBox => swap(right_arrow_box, w, h),
        LeftRightArrowBox => {
            let a2 = 0.25f32.min(0.5 * h / s);
            let (a1, a3) = (0.25f32.min(a2 * 2.0), 0.25f32.min(0.5 * w / s));
            let a4 = 0.48123f32.min(1.0 - a3 * s / (w / 2.0));
            let (dy, d, y, x1) = (s * a2, s * a1 / 2.0, h / 2.0, s * a3);
            let (x4, x2, x3) = (w - x1, w / 2.0 - w * a4 / 2.0, w / 2.0 + w * a4 / 2.0);
            let ring = [
                (0.0, y), (x1, y - dy), (x1, y - d), (x2, y - d), (x2, 0.0), (x3, 0.0), (x3, y - d), (x4, y - d), (x4, y - dy), (w, y),
                (x4, y + dy), (x4, y + d), (x3, y + d), (x3, h), (x2, h), (x2, y + d), (x1, y + d), (x1, y + dy),
            ];
            one(ring, [x2, 0.0, x3, h])
        }
        QuadArrowBox => {
            let a = s * 0.18515;
            let (b, ah, dx, dy, x, y) = (a / 2.0, a, w * 0.48123 / 2.0, h * 0.48123 / 2.0, w / 2.0, h / 2.0);
            let (x2, x7, y2, y7, x8, y8) = (x - dx, x + dx, y - dy, y + dy, w - ah, h - ah);
            let ring = [
                (0.0, y), (ah, y - a), (ah, y - b), (x2, y - b), (x2, y2), (x - b, y2), (x - b, ah), (x - a, ah), (x, 0.0), (x + a, ah), (x + b, ah), (x + b, y2), (x7, y2),
                (x7, y - b), (x8, y - b), (x8, y - a), (w, y), (x8, y + a), (x8, y + b), (x7, y + b), (x7, y7), (x + b, y7), (x + b, y8), (x + a, y8), (x, h), (x - a, y8),
                (x - b, y8), (x - b, y7), (x2, y7), (x2, y + b), (ah, y + b), (ah, y + a),
            ];
            one(ring, [x2, y2, x7, y7])
        }
        Predefined => {
            let lines = vec![vec![(w / 8.0, 0.0), (w / 8.0, h)], vec![(w * 7.0 / 8.0, 0.0), (w * 7.0 / 8.0, h)]];
            with(one(rect(0.0, 0.0, w, h), [w / 8.0, 0.0, w * 7.0 / 8.0, h]), lines)
        }
        InternalStorage => {
            let lines = vec![vec![(w / 8.0, 0.0), (w / 8.0, h)], vec![(0.0, h / 8.0), (w, h / 8.0)]];
            with(one(rect(0.0, 0.0, w, h), [w / 8.0, h / 8.0, w, h]), lines)
        }
        Document => {
            let y = |v: f32| h * v / 21600.0;
            let ring = Pen::at(0.0, 0.0).line(&[(w, 0.0), (w, y(17322.0))]).cubic((w / 2.0, y(17322.0)), (w / 2.0, y(23922.0)), (0.0, y(20172.0)));
            one(ring.ring(), [0.0, 0.0, w, y(17322.0)])
        }
        Multidocument => {
            let (x, y) = (|v: f32| w * v / 21600.0, |v: f32| h * v / 21600.0);
            // the wave of the front sheet, then the steps of the two sheets behind it
            let front = Pen::at(0.0, y(20782.0)).cubic((x(9298.0), y(23542.0)), (x(9298.0), y(18022.0)), (x(18595.0), y(18022.0)));
            let ring = front.line(&[
                (x(18595.0), y(16352.0)), (x(20000.0), y(16252.0)), (x(20000.0), y(14467.0)), (w, y(14392.0)), (w, 0.0), (x(2972.0), 0.0),
                (x(2972.0), y(1815.0)), (x(1532.0), y(1815.0)), (x(1532.0), y(3675.0)), (0.0, y(3675.0)),
            ]);
            let lines = vec![
                vec![(0.0, y(3675.0)), (x(18595.0), y(3675.0)), (x(18595.0), y(18022.0))],
                vec![(x(1532.0), y(1815.0)), (x(20000.0), y(1815.0)), (x(20000.0), y(16252.0))],
            ];
            with(one(ring.ring(), [0.0, y(3675.0), x(18595.0), y(20782.0)]), lines)
        }
        Stadium => {
            let (x, y) = (|v: f32| w * v / 21600.0, |v: f32| h * v / 21600.0);
            let ring = Pen::at(x(3475.0), 0.0).line(&[(x(18125.0), 0.0)]).arc(x(3475.0), h / 2.0, 270.0, 180.0).line(&[(x(3475.0), h)]).arc(x(3475.0), h / 2.0, 90.0, 180.0);
            one(ring.ring(), [x(1018.0), y(3163.0), x(20582.0), y(18437.0)])
        }
        ManualInput => one([(0.0, h / 5.0), (w, 0.0), (w, h), (0.0, h)], [0.0, h / 5.0, w, h]),
        ManualOperation => one([(0.0, 0.0), (w, 0.0), (w * 0.8, h), (w / 5.0, h)], [w / 5.0, 0.0, w * 0.8, h]),
        OffPage => one([(0.0, 0.0), (w, 0.0), (w, h * 0.8), (w / 2.0, h), (0.0, h * 0.8)], [0.0, 0.0, w, h * 0.8]),
        Card => one([(0.0, h / 5.0), (w / 5.0, 0.0), (w, 0.0), (w, h), (0.0, h)], [0.0, h / 5.0, w, h]),
        Tape => {
            // (on a grid of 20, which is then stretched)
            let (rx, ry) = (w / 4.0, h / 10.0);
            let ring = Pen::at(0.0, h / 10.0).arc(rx, ry, 180.0, -180.0).arc(rx, ry, 180.0, 180.0).line(&[(w, h * 0.9)]).arc(rx, ry, 0.0, -180.0).arc(rx, ry, 0.0, 180.0);
            one(ring.ring(), [0.0, h / 5.0, w, h * 0.8])
        }
        SummingJunction => {
            let [l, t, r, b] = in_oval(w, h);
            with(one(oval(w, h), [l, t, r, b]), vec![vec![(l, t), (r, b)], vec![(r, t), (l, b)]])
        }
        OrJunction => with(one(oval(w, h), in_oval(w, h)), vec![vec![(w / 2.0, 0.0), (w / 2.0, h)], vec![(0.0, h / 2.0), (w, h / 2.0)]]),
        Collate => {
            // (two triangles that meet in the middle)
            let ring = [(0.0, 0.0), (w, 0.0), (w / 2.0, h / 2.0), (w, h), (0.0, h), (w / 2.0, h / 2.0)];
            one(ring, [w / 4.0, h / 4.0, w * 0.75, h * 0.75])
        }
        Sort => {
            let ring = [(0.0, h / 2.0), (w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h)];
            with(one(ring, [w / 4.0, h / 4.0, w * 0.75, h * 0.75]), vec![vec![(0.0, h / 2.0), (w, h / 2.0)]])
        }
        Merge => one([(0.0, 0.0), (w, 0.0), (w / 2.0, h)], [w / 4.0, 0.0, w * 0.75, h / 2.0]),
        StoredData => {
            let ring = Pen::at(w / 6.0, 0.0).line(&[(w, 0.0)]).arc(w / 6.0, h / 2.0, 270.0, -180.0).line(&[(w / 6.0, h)]).arc(w / 6.0, h / 2.0, 90.0, 180.0);
            one(ring.ring(), [w / 6.0, 0.0, w * 5.0 / 6.0, h])
        }
        Delay => {
            let [_, t, r, b] = in_oval(w, h);
            one(Pen::at(0.0, 0.0).line(&[(w / 2.0, 0.0)]).arc(w / 2.0, h / 2.0, 270.0, 180.0).line(&[(0.0, h)]).ring(), [0.0, t, r, b])
        }
        SequentialStorage => {
            let (a, b, ib) = (w / 2.0, h / 2.0, in_oval(w, h)[3]);
            let ring = Pen::at(a, h).arc(a, b, 90.0, 90.0).arc(a, b, 180.0, 90.0).arc(a, b, 270.0, 90.0).arc(a, b, 0.0, h.atan2(w).to_degrees());
            one(ring.line(&[(w, ib), (w, h)]).ring(), in_oval(w, h))
        }
        DirectStorage => {
            let ring = Pen::at(w / 6.0, 0.0).line(&[(w * 5.0 / 6.0, 0.0)]).arc(w / 6.0, h / 2.0, 270.0, 180.0).line(&[(w / 6.0, h)]).arc(w / 6.0, h / 2.0, 90.0, 180.0);
            let lid = Pen::at(w * 5.0 / 6.0, h).arc(w / 6.0, h / 2.0, 90.0, 180.0).ring();
            with(one(ring.ring(), [w / 6.0, 0.0, w * 2.0 / 3.0, h]), vec![lid])
        }
        Display => {
            let ring = Pen::at(0.0, h / 2.0).line(&[(w / 6.0, 0.0), (w * 5.0 / 6.0, 0.0)]).arc(w / 6.0, h / 2.0, 270.0, 180.0).line(&[(w / 6.0, h)]);
            one(ring.ring(), [w / 6.0, 0.0, w * 5.0 / 6.0, h])
        }
        BubbleRect => bubble(w, h, tip, 0.0),
        BubbleRound => bubble(w, h, tip, s * 0.16667),
        BubbleOval => bubble_oval(w, h, tip),
        BubbleCloud => bubble_cloud(w, h, tip),
        FoldedCorner => {
            let d = s * 0.16667;
            let (x1, y2) = (w - d, h - d);
            let (x2, y1) = (x1 + d / 5.0, y2 + d / 5.0);
            let ring = [(0.0, 0.0), (w, 0.0), (w, y2), (x1, h), (0.0, h)];
            with(one(ring, [0.0, 0.0, w, y2]), vec![vec![(x1, h), (x2, y1), (w, y2)]])
        }
        // (returned above)
        Callout1 | Callout2 | Callout3 | AccentCallout1 | AccentCallout2 | AccentCallout3 | BareCallout1 | BareCallout2 | BareCallout3 | BoxAccentCallout1 | BoxAccentCallout2 | BoxAccentCallout3 => one(rect(0.0, 0.0, w, h), whole),
    }
}

fn right_arrow(w: f32, h: f32) -> Geometry {
    let dx = (w.min(h) * 0.5).min(w);
    let (x, y) = (w - dx, h / 4.0);
    let ring = [(0.0, y), (x, y), (x, 0.0), (w, h / 2.0), (x, h), (x, h - y), (0.0, h - y)];
    one(ring, [0.0, y, x + y * dx / (h / 2.0), h - y])
}

fn left_right_arrow(w: f32, h: f32) -> Geometry {
    let x = (w.min(h) * 0.5).min(w / 2.0);
    let y = h / 4.0;
    let d = y * x / (h / 2.0);
    let ring = [(0.0, h / 2.0), (x, 0.0), (x, y), (w - x, y), (w - x, 0.0), (w, h / 2.0), (w - x, h), (w - x, h - y), (x, h - y), (x, h)];
    one(ring, [x - d, y, w - x + d, h - y])
}

fn curved_right(w: f32, h: f32) -> Geometry {
    let s = w.min(h);
    let a2 = 0.5f32.min(0.5 * h / s);
    let (th, aw) = (s * 0.25f32.min(a2), s * a2);
    let hr = h / 2.0 - (th + aw) / 4.0;
    let idx = (4.0 * hr * hr - th * th).max(0.0).sqrt() * w / (2.0 * hr);
    let ah = (s * 0.25).min(idx);
    let (y3, dy) = (hr + th, (w * w - ah * ah).max(0.0).sqrt() * hr / w);
    let (dh, x) = ((aw - th) / 2.0, w - ah);
    let (sw, d2) = (dy.atan2(ah).to_degrees(), (th / 2.0).atan2(idx).to_degrees());
    let front = Pen::at(0.0, hr).arc(w, hr, 180.0, -sw).line(&[(x, hr + dy - dh), (w, h - aw / 2.0), (x, y3 + dy + dh), (x, y3 + dy)]).arc(w, hr, 180.0 - sw, sw);
    let back = Pen::at(w, th).arc(w, hr, 270.0, d2 - 90.0).arc(w, hr, 180.0 - d2, 90.0 + d2);
    solid(vec![front.ring(), back.ring()], [0.0, 0.0, w, h])
}

fn right_arrow_box(w: f32, h: f32) -> Geometry {
    let s = w.min(h);
    let a2 = 0.25f32.min(0.5 * h / s);
    let (a1, a3) = (0.25f32.min(a2 * 2.0), 0.25f32.min(w / s));
    let a4 = 0.64977f32.min(1.0 - a3 * s / w);
    let (dy, d, y) = (s * a2, s * a1 / 2.0, h / 2.0);
    let (x3, x2) = (w - s * a3, w * a4);
    let ring = [(0.0, 0.0), (x2, 0.0), (x2, y - d), (x3, y - d), (x3, y - dy), (w, y), (x3, y + dy), (x3, y + d), (x2, y + d), (x2, h), (0.0, h)];
    one(ring, [0.0, 0.0, x2, h])
}

fn circular_arrow(w: f32, h: f32) -> Geometry {
    // (in f64, as it was worked out: differences of near numbers)
    let (w, h) = (f64::from(w), f64::from(h));
    let th = w.min(h) * 0.125;
    let (x, y, end) = (w / 2.0, h / 2.0, 20457681.0 / 60000.0f64);
    let out = (x - th / 2.0, y - th / 2.0);
    let inn = (x - th * 1.5, y - th * 1.5);
    let mid = (x - th, y - th);
    let at = |(a, b): (f64, f64), deg: f64| {
        let t = (a * deg.to_radians().sin()).atan2(b * deg.to_radians().cos());
        (x + a * t.cos(), y + b * t.sin())
    };
    let seen = |p: (f64, f64)| ((p.1 - y).atan2(p.0 - x).to_degrees() + 360.0) % 360.0;
    // the middle of the base of the head
    let head = at(mid, end);
    // the head turns by 19 degrees, but no further than the inner ellipse allows
    let (dx, dy, r) = (head.0 - x, head.1 - y, inn.0.min(inn.1));
    let u4 = dx * dx - r * r;
    let u8_ = 1.0 - u4 * (dy * dy - r * r) / (dx * dx) / (dy * dy);
    let u13 = ((1.0 + u8_.sqrt()) / (u4 / dx / dy)).atan2(1.0).to_degrees();
    let u18 = ((if u13 > 0.0 { u13 } else { u13 + 360.0 }) - end + 360.0) % 360.0;
    let most = (if u18 > 180.0 { u18 - 360.0 } else { u18 }).abs();
    let most = if most.is_nan() { 0.0 } else { most };
    let turn = (end + (1142319.0 / 60000.0f64).min(most)).to_radians();
    let g = (head.0 + th * turn.cos(), head.1 + th * turn.sin());
    let b = (head.0 - th * turn.cos(), head.1 - th * turn.sin());
    // where the line of the base crosses an ellipse, the crossing nearer to `near`
    let cross = |(ra, rb): (f64, f64), near: (f64, f64)| {
        let (px, py) = ((b.0 - x) / ra, (b.1 - y) / rb);
        let (vx, vy) = ((g.0 - b.0) / ra, (g.1 - b.1) / rb);
        let (qa, qb) = (vx * vx + vy * vy, px * vx + py * vy);
        let root = (qb * qb - qa * (px * px + py * py - 1.0)).max(0.0).sqrt();
        let [first, second] = [-1.0, 1.0].map(|k| {
            let s = (-qb + k * root) / qa;
            (x + ra * (px + vx * s), y + rb * (py + vy * s))
        });
        let far = |p: (f64, f64)| (p.0 - near.0).hypot(p.1 - near.1);
        if far(first) < far(second) { first } else { second }
    };
    let (f, c) = (cross(out, g), cross(inn, b));
    // a band cut wider than the head: the head starts on the band
    let wide = (f.0 - c.0).hypot(f.1 - c.1) / 2.0 > th;
    let point = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
    let pen = Pen::at((x - out.0) as f32, y as f32).arc(out.0 as f32, out.1 as f32, 180.0, ((seen(f) + 180.0) % 360.0) as f32);
    let pen = pen.line(&[point(if wide { f } else { g }), point(at(mid, turn.to_degrees())), point(if wide { c } else { b }), point(c)]);
    let pen = pen.arc(inn.0 as f32, inn.1 as f32, seen(c) as f32, -(((seen(c) + 180.0) % 360.0) as f32));
    let ring: Vec<PtF> = pen.ring().into_iter().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
    let (x, y, ox, oy) = (x as f32, y as f32, out.0 as f32 * std::f32::consts::FRAC_1_SQRT_2, out.1 as f32 * std::f32::consts::FRAC_1_SQRT_2);
    one(ring, [x - ox, y - oy, x + ox, y + oy])
}

// ---- call-outs

fn inside(w: f32, h: f32, p: PtF) -> bool {
    p.0 >= 0.0 && p.0 <= w && p.1 >= 0.0 && p.1 <= h
}

/// A rectangle with corners of radius `c`.
fn rounded_box(w: f32, h: f32, c: f32) -> Vec<PtF> {
    let pen = Pen::at(0.0, c).arc(c, c, 180.0, 90.0).line(&[(w - c, 0.0)]).arc(c, c, 270.0, 90.0).line(&[(w, h - c)]).arc(c, c, 0.0, 90.0);
    pen.line(&[(c, h)]).arc(c, c, 90.0, 90.0).ring()
}

/// The tail of a box: its two feet stand on the side that faces the tip.
fn bubble(w: f32, h: f32, tip: Option<PtF>, c: f32) -> Geometry {
    let body = rounded_box(w, h, c);
    let i = c * 0.29;
    let text = [i, i, w - i, h - i];
    let Some((px, py)) = tip.filter(|p| !inside(w, h, *p)) else { return Geometry { body: Some(body.clone()), ..one(body, text) } };
    let (dx, dy) = (px - w / 2.0, py - h / 2.0);
    let vertical = dy.abs() > (dx * h / w).abs();
    let (x1, x2) = (w * if dx > 0.0 { 7.0 } else { 2.0 } / 12.0, w * if dx > 0.0 { 10.0 } else { 5.0 } / 12.0);
    let (y1, y2) = (h * if dy > 0.0 { 7.0 } else { 2.0 } / 12.0, h * if dy > 0.0 { 10.0 } else { 5.0 } / 12.0);
    let on = |side: bool, points: [PtF; 3]| if side { points.to_vec() } else { Vec::new() };
    let pen = Pen::at(0.0, c).arc(c, c, 180.0, 90.0).line(&on(vertical && dy < 0.0, [(x1, 0.0), (px, py), (x2, 0.0)])).line(&[(w - c, 0.0)]);
    let pen = pen.arc(c, c, 270.0, 90.0).line(&on(!vertical && dx > 0.0, [(w, y1), (px, py), (w, y2)])).line(&[(w, h - c)]);
    let pen = pen.arc(c, c, 0.0, 90.0).line(&on(vertical && dy > 0.0, [(x2, h), (px, py), (x1, h)])).line(&[(c, h)]);
    let pen = pen.arc(c, c, 90.0, 90.0).line(&on(!vertical && dx < 0.0, [(0.0, y2), (px, py), (0.0, y1)]));
    Geometry { body: Some(body), ..one(pen.ring(), text) }
}

fn bubble_oval(w: f32, h: f32, tip: Option<PtF>) -> Geometry {
    let body = oval(w, h);
    let outside = |p: &PtF| ((p.0 - w / 2.0) / (w / 2.0)).hypot((p.1 - h / 2.0) / (h / 2.0)) > 1.0;
    let ring = match tip.filter(outside) {
        None => body.clone(),
        Some(tip) => {
            let a = (w * (tip.1 - h / 2.0)).atan2(h * (tip.0 - w / 2.0));
            let (from, sweep) = (a + 11f32.to_radians(), 338f32.to_radians());
            let n = pieces(w.max(h) / 2.0, sweep);
            let round = (0..=n).map(|i| {
                let t = from + sweep * i as f32 / n as f32;
                (w / 2.0 + w / 2.0 * t.cos(), h / 2.0 + h / 2.0 * t.sin())
            });
            std::iter::once(tip).chain(round).collect()
        }
    };
    Geometry { body: Some(body), ..one(ring, in_oval(w, h)) }
}

/// The arcs of the cloud's edge and of the folds in it, on a grid of 43200.
const CLOUD: [[f32; 4]; 11] = [
    [6753.0, 9190.0, -190.5, 123.8],
    [5333.0, 7267.0, -144.1, 89.9],
    [4365.0, 5945.0, -145.8, 99.7],
    [4857.0, 6595.0, -131.0, 117.2],
    [5333.0, 7273.0, -78.7, 109.0],
    [6775.0, 9220.0, -46.3, 130.3],
    [5785.0, 7867.0, 0.6, 114.0],
    [6752.0, 9215.0, 22.5, 115.2],
    [7720.0, 10543.0, 66.2, 75.7],
    [4360.0, 5918.0, -274.9, 146.7],
    [4345.0, 5945.0, -246.8, 152.5],
];
const FOLDS: [[f32; 6]; 11] = [
    [4693.0, 26177.0, 4345.0, 5945.0, 86.7, 26.4],
    [6928.0, 34899.0, 4360.0, 5918.0, 73.6, 11.4],
    [16478.0, 39090.0, 6752.0, 9215.0, 137.6, 14.1],
    [28827.0, 34751.0, 6752.0, 9215.0, 6.5, 16.0],
    [34129.0, 22954.0, 5785.0, 7867.0, -70.3, 70.9],
    [41798.0, 15354.0, 5333.0, 7273.0, 30.3, 27.8],
    [38324.0, 5426.0, 4857.0, 6595.0, -13.7, 14.9],
    [29078.0, 3952.0, 4857.0, 6595.0, -149.2, 18.2],
    [22141.0, 4720.0, 4365.0, 5945.0, -163.5, 17.7],
    [14000.0, 5192.0, 6753.0, 9190.0, -66.7, 12.3],
    [4127.0, 15789.0, 6753.0, 9190.0, 157.7, 11.9],
];

fn bubble_cloud(w: f32, h: f32, tip: Option<PtF>) -> Geometry {
    let by = (w / 43200.0, h / 43200.0);
    let (x, y) = (|v: f32| v * by.0, |v: f32| v * by.1);
    let edge = CLOUD.iter().fold(Pen::at(x(3900.0), y(14370.0)), |pen, &[wr, hr, from, sweep]| pen.arc_stretched(wr, hr, from, sweep, by));
    // (the definition reaches past the box by 0.3 %)
    let cloud = tidy(edge.ring().into_iter().map(|p| (p.0.clamp(0.0, w), p.1.clamp(0.0, h))).collect());
    let folds = FOLDS.iter().map(|&[px, py, wr, hr, from, sweep]| Pen::at(x(px), y(py)).arc_stretched(wr, hr, from, sweep, by).ring()).collect();
    let mut rings = vec![cloud.clone()];
    if let Some((px, py)) = tip.filter(|p| !inside(w, h, *p)) {
        let s = w.min(h);
        let a = (w * (py - h / 2.0)).atan2(h * (px - w / 2.0));
        let (ex, ey) = (w / 2.0 + w / 2.0 * a.cos(), h / 2.0 + h / 2.0 * a.sin());
        let len = match (ex - px).hypot(ey - py) {
            0.0 => 1.0,
            len => len,
        };
        let (u, v) = ((ex - px) / len, (ey - py) / len);
        let gap = (len - s * 6600.0 / 21600.0) / 3.0;
        let puff = |along: f32, r: f32| Pen::at(px + u * along + r, py + v * along).arc(r, r, 0.0, 360.0).ring();
        rings.extend([
            puff(s * 4800.0 / 21600.0 + 2.0 * gap, s * 1800.0 / 21600.0),
            puff(gap + s * 1800.0 / 21600.0, s * 1200.0 / 21600.0),
            puff(0.0, s * 600.0 / 21600.0),
        ]);
    }
    let text = [w * 2977.0 / 21600.0, h * 3262.0 / 21600.0, w * 17087.0 / 21600.0, h * 17337.0 / 21600.0];
    Geometry { body: Some(cloud), lines: folds, ..solid(rings, text) }
}

/// A leader of one, two or three segments from the side of the box that faces the tip.
fn line_callout(leader: Leader, w: f32, h: f32, tip: Option<PtF>) -> Geometry {
    let Leader { segments, border, bar } = leader;
    let tip = tip.unwrap_or((w / 2.0, h / 2.0));
    let (px, py) = tip;
    let left = px < w / 2.0;
    let k = if left { -1.0 } else { 1.0 };
    let gap = 12f32.min(w * 0.08333);
    let x = if left { 0.0 } else { w } + if border && !bar { 0.0 } else { k * gap };
    let y = h * 0.1875;
    let mut lines = Vec::new();
    if bar {
        lines.push(vec![(x, 0.0), (x, h)]);
    }
    if !inside(w, h, tip) {
        let path = if px >= 0.0 && px <= w {
            // (the presets do not have this: a tip straight above or below is reached from the top or bottom edge, or
            // from the end of the bar, so that the line never crosses its box; the axes of the other case are exchanged)
            let v = if py < 0.0 { -1.0 } else { 1.0 };
            let sx = if bar { x } else if left { w * 0.1875 } else { w * 0.8125 };
            let sy = if v < 0.0 { 0.0 } else { h } + if border || bar { 0.0 } else { v * gap };
            let y2 = sy + v * gap;
            match segments {
                1 => vec![(sx, sy), tip],
                2 => vec![(sx, sy), (sx, y2), tip],
                _ => vec![(sx, sy), (sx, y2), (sx + (px - sx) * 0.8, y2), tip],
            }
        } else {
            let x2 = x + k * gap;
            match segments {
                1 => vec![(x, y), tip],
                2 => vec![(x, y), (x2, y), tip],
                _ => vec![(x, y), (x2, y), (x2, y + (py - y) * 0.8), tip],
            }
        };
        lines.push(path);
    }
    let ring = rect(0.0, 0.0, w, h);
    Geometry { lines, body: Some(ring.clone()), border, ..one(ring, [0.0, 0.0, w, h]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::dist_to_segment;

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        size: String,
        w: f32,
        h: f32,
        tip: Option<PtF>,
        rings: Vec<Vec<PtF>>,
        lines: Vec<Vec<PtF>>,
        text: [f32; 4],
    }

    fn cases() -> Vec<Case> {
        serde_json::from_str(include_str!("testdata/reference_shapes.json")).unwrap()
    }

    /// The reference table's name of a form is the id of the entry that has it, in lower case.
    fn form_named(name: &str) -> Form {
        ENTRIES.iter().find(|e| e.id == name).unwrap_or_else(|| panic!("no entry {name}")).form
    }

    fn off(p: PtF, rings: &[Vec<PtF>], lines: &[Vec<PtF>]) -> f32 {
        let closed = rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])));
        let open = lines.iter().flat_map(|l| l.windows(2).map(|w| (w[0], w[1])));
        closed.chain(open).map(|(a, b)| dist_to_segment(p, a, b)).fold(f32::MAX, f32::min)
    }

    /// Every point of the reference table lies on what is drawn here, and the text stands in the same box.
    fn agrees(forms: impl Fn(&Case) -> bool) -> usize {
        let cases: Vec<Case> = cases().into_iter().filter(|c| forms(c)).collect();
        for c in &cases {
            let g = form(form_named(&c.name), c.w, c.h, c.tip);
            let at = format!("{} {} {:?}", c.name, c.size, c.tip);
            for p in c.rings.iter().flatten() {
                assert!(off(*p, &g.rings, &[]) <= 0.5, "{at}: ring point {p:?} is {} off", off(*p, &g.rings, &[]));
            }
            for p in c.lines.iter().flatten() {
                assert!(off(*p, &g.rings, &g.lines) <= 0.5, "{at}: line point {p:?} is {} off", off(*p, &g.rings, &g.lines));
            }
            let t = [g.text.l, g.text.t, g.text.r, g.text.b];
            let want = FRect::from_pts((c.text[0], c.text[1]), (c.text[2], c.text[3]));
            assert!(t.iter().zip([want.l, want.t, want.r, want.b]).all(|(a, b)| (a - b).abs() <= 0.5), "{at}: text {t:?}, not {:?}", c.text);
        }
        cases.len()
    }

    fn under(heading: Heading) -> impl Fn(&Case) -> bool {
        move |c| ENTRIES.iter().any(|e| e.id == c.name && e.heading == heading)
    }

    #[test]
    fn the_test_data_holds_every_reference_form() {
        let names: std::collections::BTreeSet<String> = cases().into_iter().map(|c| c.name).collect();
        assert_eq!(names.len(), 88);
    }

    #[test]
    fn the_basic_forms_match_the_reference() {
        assert_eq!(agrees(under(Heading::Basic)), 27 * 4);
    }

    #[test]
    fn the_arrows_match_the_reference() {
        assert_eq!(agrees(under(Heading::Arrows)), 27 * 4);
    }

    #[test]
    fn the_flowchart_forms_match_the_reference() {
        assert_eq!(agrees(under(Heading::Flowchart)), 18 * 4);
    }

    #[test]
    fn the_call_outs_match_the_reference() {
        // (bubbles with five tips, line call-outs with the two beside the box)
        assert_eq!(agrees(under(Heading::Callouts)), 4 * 4 * 5 + 12 * 4 * 2);
    }

    #[test]
    fn diamond_parallelogram_and_can_have_the_presets_points() {
        assert_eq!(form(Form::Diamond, 200.0, 100.0, None).rings, vec![vec![(0.0, 50.0), (100.0, 0.0), (200.0, 50.0), (100.0, 100.0)]]);
        // a quarter of the shorter side
        assert_eq!(form(Form::Parallelogram, 200.0, 100.0, None).rings, vec![vec![(0.0, 100.0), (25.0, 0.0), (200.0, 0.0), (175.0, 100.0)]]);
        let can = form(Form::Can, 100.0, 200.0, None);
        for p in [(0.0, 12.5), (50.0, 0.0), (100.0, 12.5), (100.0, 187.5), (50.0, 200.0), (0.0, 187.5)] {
            assert!(off(p, &can.rings, &[]) < 0.3, "{p:?}");
        }
        // the front of the lid, and the text below it
        assert!(off((50.0, 25.0), &[], &can.lines) < 0.3);
        assert_eq!(can.text.t, 25.0);
    }

    #[test]
    fn document_terminator_and_folded_corner_have_the_presets_points() {
        let doc = form(Form::Document, 216.0, 216.0, None);
        for p in [(0.0, 0.0), (216.0, 0.0), (216.0, 173.22), (0.0, 201.72)] {
            assert!(off(p, &doc.rings, &[]) < 0.3, "{p:?}");
        }
        let term = form(Form::Stadium, 216.0, 100.0, None);
        for p in [(34.75, 0.0), (181.25, 0.0), (216.0, 50.0), (34.75, 100.0), (0.0, 50.0)] {
            assert!(off(p, &term.rings, &[]) < 0.3, "{p:?}");
        }
        let folded = form(Form::FoldedCorner, 120.0, 60.0, None);
        assert_eq!(folded.rings[0].len(), 5);
        assert!((folded.rings[0][2].1 - 50.0).abs() < 0.01 && (folded.rings[0][3].0 - 110.0).abs() < 0.01);
        assert_eq!(folded.lines.len(), 1);
        assert!(!Form::FoldedCorner.is_callout());
    }

    #[test]
    fn no_form_gives_a_number_that_is_none() {
        for e in &ENTRIES {
            for (w, h) in [(0.0, 0.0), (1.0, 1.0), (5000.0, 5000.0), (5000.0, 1.0), (1.0, 5000.0), (0.0, 300.0)] {
                for tip in [None, Some((-50.0, -50.0)), Some((w / 2.0, h + 40.0)), Some((w / 2.0, h / 2.0))] {
                    let g = form(e.form, w, h, tip);
                    let mut all = g.rings.iter().chain(&g.lines).chain(g.body.iter()).flatten();
                    assert!(all.all(|p| p.0.is_finite() && p.1.is_finite()), "{} {w}x{h} {tip:?}", e.id);
                    assert!([g.text.l, g.text.t, g.text.r, g.text.b].iter().all(|v| v.is_finite()), "{} {w}x{h}", e.id);
                    assert!(!g.rings.is_empty() && g.rings.iter().all(|r| r.len() >= 2), "{} {w}x{h}", e.id);
                }
            }
        }
    }

    #[test]
    fn the_picker_holds_the_entries_under_their_headings() {
        let count = |h| ENTRIES.iter().filter(|e| e.heading == h).count();
        assert_eq!(Heading::ALL.map(count), [33, 27, 28, 17]);
        let ids: std::collections::BTreeSet<&str> = ENTRIES.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), 105, "no id twice");
        let forms: std::collections::HashSet<String> = ENTRIES.iter().map(|e| format!("{:?}", e.form)).collect();
        assert_eq!(forms.len(), 96);
        assert_eq!(first_entry().id, "triangle");
        assert_eq!(ENTRIES.iter().filter(|e| e.rounded).map(|e| e.id).collect::<Vec<_>>(), ["roundrect", "alternateProcess"]);
    }

    #[test]
    fn every_entry_has_a_name() {
        for e in &ENTRIES {
            assert!(!crate::text::shape_name(e.id).is_empty(), "{}", e.id);
        }
    }

    #[test]
    fn no_leader_crosses_its_own_box() {
        let (w, h) = (120.0f32, 60.0);
        let within = |p: PtF| p.0 > 0.5 && p.0 < w - 0.5 && p.1 > 0.5 && p.1 < h - 0.5;
        for e in ENTRIES.iter().filter(|e| e.form.leader().is_some()) {
            for i in -12..=12 {
                for j in -12..=12 {
                    let tip = (w / 2.0 + i as f32 * 17.0, h / 2.0 + j as f32 * 11.0);
                    let g = form(e.form, w, h, Some(tip));
                    for s in g.lines.iter().flat_map(|l| l.windows(2)) {
                        let crosses = (0..=40).any(|k| {
                            let t = k as f32 / 40.0;
                            within((s[0].0 + (s[1].0 - s[0].0) * t, s[0].1 + (s[1].1 - s[0].1) * t))
                        });
                        assert!(!crosses, "{} tip {tip:?}: {s:?}", e.id);
                    }
                }
            }
        }
    }
}
