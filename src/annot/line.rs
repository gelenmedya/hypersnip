//! The shape of a line or an arrow, pure: the way it takes (its course), its two ends and its dashes, as plain geometry in the picture's
//! pixels. The screen, the file, the hit test, the background fills and the small pictures of the line options all read it from here,
//! so that they cannot disagree.

use std::sync::Arc;

use super::boxed::{TextSize, turn};
use super::model::{FRect, Grip, LINE_HEIGHT, PtF, Tool, arrow_shape, dist_to_segment};
use super::text_layout::{Layout, TextFont};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Straight,
    /// Horizontal and vertical segments only.
    Elbow,
    Curved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum End {
    #[default]
    None,
    Arrow,
    OpenArrow,
    Triangle,
    Diamond,
    HollowDiamond,
    Circle,
    /// A short stroke across the line: a T.
    Bar,
}

impl Route {
    pub const ALL: [Route; 3] = [Route::Straight, Route::Elbow, Route::Curved];
}

impl Dash {
    pub const ALL: [Dash; 3] = [Dash::Solid, Dash::Dashed, Dash::Dotted];
}

impl End {
    pub const ALL: [End; 8] = [End::None, End::Arrow, End::OpenArrow, End::Triangle, End::Diamond, End::HollowDiamond, End::Circle, End::Bar];

    /// Its length along the line, in heads (the length of the filled arrow's).
    fn length(self) -> f32 {
        match self {
            End::None => 0.0,
            End::Arrow | End::Triangle => 1.0,
            End::OpenArrow => 0.95,
            End::Diamond | End::HollowDiamond => 1.35,
            End::Circle => 0.7,
            End::Bar => 0.4,
        }
    }

    /// How far before the tip the stroke stops, in heads. (A hollow end: where the line leaves its outline.)
    fn stop(self) -> f32 {
        match self {
            End::None | End::Triangle | End::HollowDiamond | End::Bar => 0.0,
            End::Arrow => 0.8,
            End::OpenArrow => 0.12,
            End::Diamond => 1.2,
            End::Circle => 0.5,
        }
    }
}

/// What can be chosen about a line besides its colour and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Look {
    pub route: Route,
    pub dash: Dash,
    pub start: End,
    pub end: End,
}

/// One choice of the line options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Route(Route),
    Dash(Dash),
    Start(End),
    End(End),
}

impl Look {
    /// What `tool` starts with: the arrow has its head, the line has none.
    pub fn of(tool: Tool) -> Look {
        Look { end: if tool == Tool::Arrow { End::Arrow } else { End::None }, ..Look::default() }
    }

    pub fn with(self, choice: Choice) -> Look {
        match choice {
            Choice::Route(route) => Look { route, ..self },
            Choice::Dash(dash) => Look { dash, ..self },
            Choice::Start(start) => Look { start, ..self },
            Choice::End(end) => Look { end, ..self },
        }
    }

    pub fn has(self, choice: Choice) -> bool {
        self.with(choice) == self
    }
}

/// Which side of its line a text stands on. Where the line is steeper than 45 degrees, above is left of it and below right of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Above,
    On,
    Below,
}

/// Where along its line a text stands. Left and right are kept as such, so that they stay at their end when the line changes.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Place {
    Left,
    #[default]
    Centre,
    Right,
    /// A share of the way from the start, where a drag put it.
    At(f32),
}

/// What can be chosen about a line's text.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LabelLook {
    pub font: TextFont,
    pub size: TextSize,
    pub side: Side,
    pub place: Place,
    /// Turned with the line, never upside down.
    pub turn: bool,
}

/// One choice of the strip at a line's text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LabelChoice {
    Side(Side),
    Place(Place),
    Turn(bool),
    Font(TextFont),
    Size(TextSize),
}

impl LabelLook {
    pub fn with(self, choice: LabelChoice) -> LabelLook {
        match choice {
            LabelChoice::Side(side) => LabelLook { side, ..self },
            LabelChoice::Place(place) => LabelLook { place, ..self },
            LabelChoice::Turn(turn) => LabelLook { turn, ..self },
            LabelChoice::Font(font) => LabelLook { font, ..self },
            LabelChoice::Size(size) => LabelLook { size, ..self },
        }
    }

    pub fn has(self, choice: LabelChoice) -> bool {
        self.with(choice) == self
    }
}

/// A line's text. Every line has one; an empty one is no text.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Label {
    pub text: String,
    /// Made with markdown.
    pub md: bool,
    pub look: LabelLook,
    /// The letters' size, picture pixels. The line's own width does not change it.
    pub em: f32,
    /// Derived from the others (see `Item::relayout`): its rows, and its size.
    pub layout: Arc<Layout>,
}

impl Label {
    pub fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// The width of the contrasting edge around the letters.
    pub fn edge(&self) -> f32 {
        (self.em / 8.0).round().max(1.0)
    }

    /// The room between the letters and the ends of the gap, or an end of the line.
    fn pad(&self) -> f32 {
        self.em * 0.3
    }
}

/// Where a line's text stands: everything that paints, picks, cuts or drags it reads this one answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub centre: PtF,
    /// Radians.
    pub angle: f32,
    /// The letters' box, upright.
    pub w: f32,
    pub h: f32,
    /// The side in effect: a text without room on the line stands above it.
    pub side: Side,
    /// The line is steeper than 45 degrees here.
    pub steep: bool,
    /// How far along the course it stands, and how long that is.
    pub along: f32,
    pub length: f32,
}

impl Placed {
    /// The top-left of the upright box, on whole pixels as the letters are drawn.
    pub fn origin(&self) -> PtF {
        ((self.centre.0 - self.w / 2.0).round(), (self.centre.1 - self.h / 2.0).round())
    }

    /// A point of the picture, as the upright box sees it.
    pub fn to_local(self, p: PtF) -> PtF {
        turn(p, self.centre, -self.angle)
    }

    /// Whether `p` is on the box grown by `grow`.
    pub fn contains(&self, p: PtF, grow: f32) -> bool {
        let q = self.to_local(p);
        (q.0 - self.centre.0).abs() <= self.w / 2.0 + grow && (q.1 - self.centre.1).abs() <= self.h / 2.0 + grow
    }

    /// The upright rectangle around the turned box grown by `grow`.
    pub fn around(&self, grow: f32) -> FRect {
        let (x, y) = (self.w / 2.0 + grow, self.h / 2.0 + grow);
        let corners = [(-x, -y), (x, -y), (x, y), (-x, y)].map(|(dx, dy)| turn((self.centre.0 + dx, self.centre.1 + dy), self.centre, self.angle));
        corners.into_iter().fold(FRect::from_pts(corners[0], corners[0]), |r, p| r.union(&FRect::from_pts(p, p)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub a: PtF,
    pub b: PtF,
    /// The points it runs through between its ends. An elbow reads only the first, for its middle segment; the others are kept for
    /// the day the route is changed back.
    pub bends: Vec<PtF>,
    pub look: Look,
    pub label: Label,
}

/// Parts shorter than this (times the unit) get no handle to bend them.
const PART_MIN: f32 = 36.0;
/// How far a curve without bend points swings out, as a share of its length.
const BOW: f32 = 0.2;
/// Points closer than this are one point.
const SAME: f32 = 0.01;

fn dist(a: PtF, b: PtF) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn mix(a: PtF, b: PtF, t: f32) -> PtF {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

impl Shape {
    pub fn new(a: PtF, b: PtF, look: Look) -> Shape {
        // (as at 100 %, as a rectangle's: the document sets the size for its screen)
        Shape { a, b, bends: Vec::new(), look, label: Label { em: TextSize::M.em(1.0), ..Label::default() } }
    }

    pub fn translate(&self, d: PtF) -> Shape {
        let mv = |p: PtF| (p.0 + d.0, p.1 + d.1);
        Shape { a: mv(self.a), b: mv(self.b), bends: self.bends.iter().map(|p| mv(*p)).collect(), look: self.look, label: self.label.clone() }
    }

    /// Whether an elbow leaves and arrives horizontally: its middle segment is then the vertical one.
    pub fn across(&self) -> bool {
        (self.b.0 - self.a.0).abs() >= (self.b.1 - self.a.1).abs()
    }

    /// The point a curve without bend points runs through: beside its middle, above it for a line drawn to the right.
    fn bow(&self) -> PtF {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        let m = mix(self.a, self.b, 0.5);
        (m.0 + dy * BOW, m.1 - dx * BOW)
    }

    fn elbow(&self) -> Vec<PtF> {
        let (a, b) = (self.a, self.b);
        let bend = self.bends.first();
        if self.across() {
            let x = bend.map_or((a.0 + b.0) / 2.0, |p| p.0);
            if (a.1 - b.1).abs() < 0.5 { vec![a, b] } else { vec![a, (x, a.1), (x, b.1), b] }
        } else {
            let y = bend.map_or((a.1 + b.1) / 2.0, |p| p.1);
            if (a.0 - b.0).abs() < 0.5 { vec![a, b] } else { vec![a, (a.0, y), (b.0, y), b] }
        }
    }

    /// The line's parts between the points it must pass: one more than there are bend points (a curve without any has its own).
    fn parts(&self) -> Vec<Vec<PtF>> {
        let mut knots = vec![self.a];
        knots.extend(&self.bends);
        if self.look.route == Route::Curved && self.bends.is_empty() {
            knots.push(self.bow());
        }
        knots.push(self.b);
        if self.look.route == Route::Curved { spline(&knots) } else { knots.windows(2).map(|w| w.to_vec()).collect() }
    }

    /// The points of the line from its start to its end; a curve as so many short pieces that no corner shows.
    pub fn course(&self) -> Vec<PtF> {
        let points = if self.look.route == Route::Elbow { self.elbow() } else { self.parts().concat() };
        let mut out: Vec<PtF> = Vec::with_capacity(points.len());
        for p in points {
            if out.last().is_none_or(|q| dist(*q, p) > SAME) {
                out.push(p);
            }
        }
        if out.len() < 2 { vec![self.a, self.b] } else { out }
    }

    /// What the line can be bent by, besides its two ends: the bend points, then a lighter handle in the middle of every part that is
    /// long enough, or an elbow's middle segment. `unit`: picture pixels of a logical pixel on the screen.
    pub fn handles(&self, unit: f32) -> Vec<(Grip, PtF)> {
        if self.look.route == Route::Elbow {
            return match self.elbow()[..] {
                [_, p, q, _] => vec![(Grip::Middle, mix(p, q, 0.5))],
                _ => Vec::new(),
            };
        }
        let mut out: Vec<(Grip, PtF)> = self.bends.iter().enumerate().map(|(i, p)| (Grip::Bend(i), *p)).collect();
        if self.look.route == Route::Curved && self.bends.is_empty() {
            if dist(self.a, self.b) >= PART_MIN * unit {
                out.push((Grip::NewBend(0), self.bow()));
            }
            return out;
        }
        for (i, part) in self.parts().iter().enumerate() {
            let part = Ruler::new(part);
            if part.length() >= PART_MIN * unit {
                out.push((Grip::NewBend(i), part.along(part.length() / 2.0)));
            }
        }
        out
    }

    /// The shape with one of its [`Shape::handles`] dragged to `p`.
    pub fn bent(&self, grip: Grip, p: PtF) -> Shape {
        let mut s = self.clone();
        match grip {
            Grip::NewBend(i) if i <= s.bends.len() => s.bends.insert(i, p),
            Grip::Bend(i) if i < s.bends.len() => s.bends[i] = p,
            Grip::Middle if s.bends.is_empty() => s.bends.push(p),
            Grip::Middle => s.bends[0] = p,
            _ => {}
        }
        s
    }

    /// Whether `p` is on the line, one of its ends or its text, within `tol`.
    pub fn hit(&self, p: PtF, width: f32, tol: f32) -> bool {
        let reach = width / 2.0 + tol;
        self.course().windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach)
            || drawn(self, width).heads.iter().any(|h| h.near(p, reach))
            || self.text_at(p, width, tol)
    }

    /// Whether `p` is on the text, within `tol`.
    pub fn text_at(&self, p: PtF, width: f32, tol: f32) -> bool {
        self.label.has_text() && self.place_label(width).contains(p, tol)
    }

    /// The share of the course nearest to `p`, as a distance from its start.
    pub fn nearest_along(&self, p: PtF) -> f32 {
        let course = self.course();
        let mut best = (f32::MAX, 0.0);
        let mut sum = 0.0;
        for w in course.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let long = dx.hypot(dy);
            let t = if long <= 0.0 { 0.0 } else { (((p.0 - w[0].0) * dx + (p.1 - w[0].1) * dy) / (long * long)).clamp(0.0, 1.0) };
            let d = dist(p, mix(w[0], w[1], t));
            if d < best.0 {
                best = (d, sum + long * t);
            }
            sum += long;
        }
        best.1
    }

    /// Where the text stands, for a stroke of `width`. An empty one has a place too, for the caret of the first letter.
    pub fn place_label(&self, width: f32) -> Placed {
        let label = &self.label;
        let course = self.course();
        let ruler = Ruler::new(&course);
        let long = ruler.length();
        let (w, h) = (label.layout.width.max(2.0), label.layout.height.max(label.em * LINE_HEIGHT));
        let turned = label.look.turn;
        // (the direction of the course at `d`, from a pixel before it to a pixel after)
        let toward = |d: f32| {
            let (p, q) = (ruler.along((d - 1.0).max(0.0)), ruler.along((d + 1.0).min(long)));
            let n = dist(p, q);
            if n <= SAME { (1.0, 0.0) } else { ((q.0 - p.0) / n, (q.1 - p.1) / n) }
        };
        // how much of the course the box takes up
        let span = |u: PtF| if turned { w } else { u.0.abs() * w + u.1.abs() * h };
        let (start, end) = end_lengths(self.look, width, long);
        let pad = label.pad();
        let mut d = match label.look.place {
            Place::Centre => long / 2.0,
            Place::At(share) => share.clamp(0.0, 1.0) * long,
            side => {
                let across = self.across();
                let left_is_start = if across { self.a.0 <= self.b.0 } else { self.a.1 >= self.b.1 };
                let from_start = (side == Place::Left) == left_is_start;
                let head = if from_start { start } else { end };
                let near = (head + label.em).min(long / 2.0);
                let inset = head + pad + span(toward(if from_start { near } else { long - near })) / 2.0;
                if 2.0 * inset > long {
                    long / 2.0
                } else if from_start {
                    inset
                } else {
                    long - inset
                }
            }
        };
        let mut side = label.look.side;
        if side == Side::On {
            let half = span(toward(d)) / 2.0 + pad;
            let (from, to) = (start + half, long - end - half);
            if from <= to {
                d = d.clamp(from, to);
            } else {
                side = Side::Above;
            }
        }
        let u = toward(d);
        let q = ruler.along(d);
        let mut angle = if turned { u.1.atan2(u.0) } else { 0.0 };
        // (never upside down; a vertical part reads from bottom to top)
        let quarter = std::f32::consts::FRAC_PI_2;
        if angle >= quarter - 1e-3 {
            angle -= std::f32::consts::PI;
        } else if angle < -quarter - 1e-3 {
            angle += std::f32::consts::PI;
        }
        let steep = u.1.abs() > u.0.abs() + 1e-3;
        // the normal that points up, or left on a steep line: above
        let mut n = (-u.1, u.0);
        if (steep && n.0 > 0.0) || (!steep && n.1 > 0.0) {
            n = (-n.0, -n.1);
        }
        let sign = match side {
            Side::Above => 1.0,
            Side::On => 0.0,
            Side::Below => -1.0,
        };
        let centre = if sign == 0.0 {
            q
        } else {
            let half = if turned { h / 2.0 } else { (n.0.abs() * w + n.1.abs() * h) / 2.0 };
            let off = half + width / 2.0 + label.edge() + label.em * 0.15;
            let at = |off: f32| (q.0 + n.0 * off * sign, q.1 + n.1 * off * sign);
            // (a bend or a curve may run into the text: it then stands further out, as far as that frees it)
            let grow = width / 2.0 + 1.0;
            let (x, y) = (w / 2.0 + grow, h / 2.0 + grow);
            let reach = w + h;
            let near: Vec<(PtF, PtF)> = course.windows(2).zip(ruler.at.windows(2)).filter(|(_, s)| s[1] >= d - reach && s[0] <= d + reach).map(|(p, _)| (p[0], p[1])).collect();
            let free = |off: f32| near.iter().all(|&(a, b)| share_inside(a, b, at(off), angle, (x, y)).is_none());
            // (a sharp fold that no distance frees keeps the text by the line)
            let steps = (reach / 2.0).ceil() as usize;
            let off = (0..=steps).map(|k| off + k as f32 * 2.0).find(|o| free(*o)).unwrap_or(off);
            (q.0 + n.0 * off * sign, q.1 + n.1 * off * sign)
        };
        Placed { centre, angle, w, h, side, steep, along: d, length: long }
    }
}

/// A centripetal Catmull-Rom spline: it passes through every point, and makes no loops where points lie close together. One polyline
/// for each pair of neighbours.
fn spline(knots: &[PtF]) -> Vec<Vec<PtF>> {
    // (points on top of each other have no direction between them: the curve sees one of them)
    let mut distinct: Vec<PtF> = Vec::new();
    let mut from = Vec::with_capacity(knots.len());
    for p in knots {
        if distinct.last().is_none_or(|q| dist(*q, *p) > SAME) {
            distinct.push(*p);
        }
        from.push(distinct.len() - 1);
    }
    from.windows(2).zip(knots.windows(2)).map(|(ix, pair)| if ix[0] == ix[1] { pair.to_vec() } else { spline_part(&distinct, ix[0]) }).collect()
}

/// The part from `p[i]` to `p[i + 1]`, neighbours in `p` being apart.
fn spline_part(p: &[PtF], i: usize) -> Vec<PtF> {
    let (p1, p2) = (p[i], p[i + 1]);
    // (beyond the ends: the neighbour mirrored)
    let p0 = if i > 0 { p[i - 1] } else { mix(p2, p1, 2.0) };
    let p3 = if i + 2 < p.len() { p[i + 2] } else { mix(p1, p2, 2.0) };
    let t1 = dist(p0, p1).sqrt();
    let t2 = t1 + dist(p1, p2).sqrt();
    let t3 = t2 + dist(p2, p3).sqrt();
    let at = |t: f32| {
        let a = mix(p0, p1, t / t1);
        let b = mix(p1, p2, (t - t1) / (t2 - t1));
        let c = mix(p2, p3, (t - t2) / (t3 - t2));
        mix(mix(a, b, t / t2), mix(b, c, (t - t1) / (t3 - t1)), (t - t1) / (t2 - t1))
    };
    let sample = |n: usize| -> Vec<PtF> { (0..=n).map(|k| if k == 0 { p1 } else if k == n { p2 } else { at(t1 + (t2 - t1) * k as f32 / n as f32) }).collect() };
    // (pieces of two pixels; longer ones only on a line longer than any screen is wide)
    sample(((length(&sample(8)) / 2.0).ceil() as usize).clamp(2, 2000))
}

fn length(points: &[PtF]) -> f32 {
    points.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// A polyline with the distance of each of its points from the beginning, so that places along it are found without walking it.
struct Ruler<'a> {
    points: &'a [PtF],
    at: Vec<f32>,
}

impl<'a> Ruler<'a> {
    fn new(points: &'a [PtF]) -> Ruler<'a> {
        let mut at = Vec::with_capacity(points.len());
        let mut sum = 0.0;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                sum += dist(points[i - 1], *p);
            }
            at.push(sum);
        }
        Ruler { points, at }
    }

    fn length(&self) -> f32 {
        self.at[self.at.len() - 1]
    }

    /// The point `d` along the line (its end, when it is shorter).
    fn along(&self, d: f32) -> PtF {
        let i = self.at.partition_point(|at| *at < d);
        if i == 0 {
            return self.points[0];
        }
        if i == self.at.len() {
            return self.points[i - 1];
        }
        mix(self.points[i - 1], self.points[i], (d - self.at[i - 1]) / (self.at[i] - self.at[i - 1]))
    }

    /// The part between the distances `from` and `to`.
    fn piece(&self, from: f32, to: f32) -> Vec<PtF> {
        let (first, last) = (self.at.partition_point(|at| *at <= from), self.at.partition_point(|at| *at < to));
        let between = if first < last { &self.points[first..last] } else { &[] };
        [&[self.along(from)], between, &[self.along(to)]].concat()
    }
}

/// One end as it is painted. Closed outlines do not repeat their first point.
#[derive(Clone, Debug, PartialEq)]
pub enum Head {
    /// Filled, with a rim of [`rim`] around it that rounds its corners.
    Filled(Vec<PtF>),
    /// An outline of [`thin`] with nothing inside.
    Hollow(Vec<PtF>),
    /// Strokes of the line's own width: an open arrow's two, or a bar.
    Open(Vec<PtF>),
    Disc(PtF, f32),
}

/// The width of a filled end's rim, for a line of `width`.
pub fn rim(width: f32) -> f32 {
    width * 0.5
}

/// The width of a hollow end's outline, for a line of `width`.
pub fn thin(width: f32) -> f32 {
    (width * 0.6).max(1.2)
}

impl Head {
    /// Whether `p` is on the end or inside its outline, within `reach`.
    fn near(&self, p: PtF, reach: f32) -> bool {
        match self {
            Head::Disc(c, r) => dist(*c, p) <= r + reach,
            Head::Open(v) => v.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach),
            Head::Filled(v) | Head::Hollow(v) => inside(v, p) || (0..v.len()).any(|i| dist_to_segment(p, v[i], v[(i + 1) % v.len()]) <= reach),
        }
    }
}

/// Whether `p` is inside the convex outline.
fn inside(outline: &[PtF], p: PtF) -> bool {
    let side = |i: usize| {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    (0..outline.len()).all(|i| side(i) >= 0.0) || (0..outline.len()).all(|i| side(i) <= 0.0)
}

/// How the stroke between the ends is painted.
#[derive(Clone, Debug, PartialEq)]
pub enum Pieces {
    /// The whole shaft, with round ends and corners.
    Solid,
    /// These parts of it, with flat ends and round corners.
    Dashes(Vec<Vec<PtF>>),
    /// Discs as wide as the line.
    Dots(Vec<PtF>),
    /// A solid shaft with a gap for its text: these parts, with round ends and corners.
    Cut(Vec<Vec<PtF>>),
}

/// What is painted of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// The course without what the ends cover.
    pub shaft: Vec<PtF>,
    pub pieces: Pieces,
    pub heads: Vec<Head>,
}

/// The line as it is painted with a stroke of `width`, with a gap where its text stands on it.
pub fn drawn(s: &Shape, width: f32) -> Drawn {
    let mut d = drawn_whole(s, width);
    if s.label.has_text() && s.label.look.side == Side::On {
        let at = s.place_label(width);
        if at.side == Side::On {
            d.pieces = cut(&d, &at, (s.label.pad(), s.label.edge()), width);
        }
    }
    d
}

/// The stroke without what lies in the text's box. The shaft stays whole: fills and picking read it. The ends are not cut.
fn cut(d: &Drawn, at: &Placed, (pad, edge): (f32, f32), width: f32) -> Pieces {
    // (a round end or a dot reaches half a width further, and a flat end's corner may too)
    let (x, y) = (at.w / 2.0 + pad + width / 2.0, at.h / 2.0 + edge + width / 2.0);
    let local = |p: PtF| {
        let q = at.to_local(p);
        (q.0 - at.centre.0, q.1 - at.centre.1)
    };
    let inside = |a: PtF, b: PtF| share_inside(a, b, at.centre, at.angle, (x, y));
    let clip = |line: &[PtF], out: &mut Vec<Vec<PtF>>| {
        let mut part: Vec<PtF> = Vec::new();
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            if part.is_empty() {
                part.push(a);
            }
            match inside(a, b) {
                None => part.push(b),
                Some((from, to)) => {
                    if from > 0.0 {
                        part.push(mix(a, b, from));
                        out.push(std::mem::take(&mut part));
                    } else {
                        part.clear();
                    }
                    if to < 1.0 {
                        part = vec![mix(a, b, to), b];
                    }
                }
            }
        }
        if part.len() > 1 {
            out.push(part);
        }
    };
    let mut out = Vec::new();
    match &d.pieces {
        Pieces::Solid => {
            clip(&d.shaft, &mut out);
            Pieces::Cut(out)
        }
        Pieces::Dashes(v) => {
            v.iter().for_each(|dash| clip(dash, &mut out));
            Pieces::Dashes(out)
        }
        Pieces::Dots(v) => Pieces::Dots(v.iter().copied().filter(|p| {
            let q = local(*p);
            q.0.abs() >= x || q.1.abs() >= y
        }).collect()),
        Pieces::Cut(v) => Pieces::Cut(v.clone()),
    }
}

/// The shares of the way from `a` to `b` between which it lies in the box of half sizes `x` and `y` around `centre`, turned by
/// `angle`.
fn share_inside(a: PtF, b: PtF, centre: PtF, angle: f32, (x, y): (f32, f32)) -> Option<(f32, f32)> {
    let local = |p: PtF| {
        let q = turn(p, centre, -angle);
        (q.0 - centre.0, q.1 - centre.1)
    };
    let (a, b) = (local(a), local(b));
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (p, q, half) in [(a.0, b.0, x), (a.1, b.1, y)] {
        let d = q - p;
        if d.abs() < 1e-6 {
            if p.abs() >= half {
                return None;
            }
        } else {
            let (s, t) = ((-half - p) / d, (half - p) / d);
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
    }
    (from < to).then_some((from, to))
}

/// How much of a course of length `long` the two ends take, for a stroke of `width`.
fn end_lengths(look: Look, width: f32, long: f32) -> (f32, f32) {
    let head = width * 3.4 + 8.0;
    // (as `drawn_sized` shrinks them on a short line)
    let wanted = (look.start.length() + look.end.length()) * head;
    let head = if wanted > long * 0.75 { head * long * 0.75 / wanted } else { head };
    (look.start.length() * head, look.end.length() * head)
}

fn drawn_whole(s: &Shape, width: f32) -> Drawn {
    // The plain arrow, as it always was: its pixels in the file must not change, and the general way rounds differently.
    if s.bends.is_empty() && s.look == Look::of(Tool::Arrow) {
        let h = arrow_shape(s.a, s.b, width);
        return Drawn { shaft: vec![s.a, h.shaft_end], pieces: Pieces::Solid, heads: vec![Head::Filled(vec![h.tip, h.left, h.right])] };
    }
    drawn_sized(s, width, width * 3.4 + 8.0, 1.0)
}

/// [`drawn`] (without a text) with ends of another size (`head`: the filled arrow's length) and a pattern `pattern` times as long, for small pictures.
pub fn drawn_sized(s: &Shape, width: f32, head: f32, pattern: f32) -> Drawn {
    let course = s.course();
    let long = length(&course);
    if long <= SAME {
        return Drawn { shaft: course, pieces: Pieces::Solid, heads: Vec::new() };
    }
    // both ends together take no more than most of a short line
    let wanted = (s.look.start.length() + s.look.end.length()) * head;
    let head = if wanted > long * 0.75 { head * long * 0.75 / wanted } else { head };
    let curved = s.look.route == Route::Curved;
    // (the round end of a stroke, or a dot, reaches half a width further; a dash does not)
    let over = if s.look.dash == Dash::Dashed { 0.0 } else { width / 2.0 };
    let back: Vec<PtF> = course.iter().rev().copied().collect();
    let (start, from) = end_of(s.look.start, &course, head, curved, over);
    let (end, to) = end_of(s.look.end, &back, head, curved, over);
    let shaft = Ruler::new(&course).piece(from.min(long), (long - to).max(from).min(long));
    let pieces = pieces(&shaft, s.look.dash, width, pattern);
    Drawn { shaft, pieces, heads: start.into_iter().chain(end).collect() }
}

/// The end at the first point of `course`, and how far along it the stroke begins.
fn end_of(end: End, course: &[PtF], head: f32, curved: bool, over: f32) -> (Option<Head>, f32) {
    let long = end.length() * head;
    if end == End::None {
        return (None, 0.0);
    }
    let tip = course[0];
    // A curve bends within the length of its end: the end lies along the chord, or it would look tilted.
    let behind = if curved { chord(course, long) } else { course[1] };
    let d = dist(tip, behind);
    let u = ((tip.0 - behind.0) / d, (tip.1 - behind.1) / d);
    let at = |back: f32, side: f32| (tip.0 - u.0 * back - u.1 * side, tip.1 - u.1 * back + u.0 * side);
    let half = head * 0.48;
    let triangle = || vec![tip, at(long, half), at(long, -half)];
    let diamond = || vec![tip, at(long / 2.0, half * 0.9), at(long, 0.0), at(long / 2.0, -half * 0.9)];
    let shape = match end {
        End::Arrow => Head::Filled(triangle()),
        End::Triangle => Head::Hollow(triangle()),
        End::Diamond => Head::Filled(diamond()),
        End::HollowDiamond => Head::Hollow(diamond()),
        End::Circle => Head::Disc(at(long / 2.0, 0.0), long / 2.0),
        End::Bar => Head::Open(vec![at(0.0, half), at(0.0, -half)]),
        End::OpenArrow | End::None => Head::Open(vec![at(long, half), tip, at(long, -half)]),
    };
    let ruler = Ruler::new(course);
    let covers = |p: PtF| match &shape {
        Head::Disc(c, r) => dist(*c, p) <= *r,
        Head::Filled(v) | Head::Hollow(v) => inside(v, p),
        Head::Open(_) => true,
    };
    // where the line leaves the outline (it may do so at its side, when a bend is close to the tip)
    let leaves = || {
        const STEP: f32 = 0.25;
        let steps = (long * 1.2 / STEP).ceil() as usize;
        (0..=steps).rev().map(|k| k as f32 * STEP).find(|d| covers(ruler.along(*d))).unwrap_or(0.0) + STEP
    };
    let stop = end.stop() * head;
    let begins = if matches!(shape, Head::Hollow(_)) {
        leaves() + over
    } else if covers(ruler.along(stop)) {
        stop
    } else {
        leaves()
    };
    (Some(shape), begins)
}

/// The first point of the course that is `d` away from its beginning, as the crow flies.
fn chord(course: &[PtF], d: f32) -> PtF {
    for w in course.windows(2) {
        let (p, q) = (dist(course[0], w[0]), dist(course[0], w[1]));
        if q >= d && q > p {
            return mix(w[0], w[1], ((d - p) / (q - p)).clamp(0.0, 1.0));
        }
    }
    // (a loop that comes back to its beginning has no point that far: the next one tells the direction)
    let last = course[course.len() - 1];
    if dist(course[0], last) > SAME { last } else { course[1] }
}

/// The pattern runs on along the whole shaft, around its corners, and is stretched a little so that it begins and ends with a dash.
/// (The border of a rectangle is cut by the same, see `boxed`.)
pub(super) fn pieces(shaft: &[PtF], dash: Dash, width: f32, pattern: f32) -> Pieces {
    let shaft = Ruler::new(shaft);
    let long = shaft.length();
    match dash {
        Dash::Solid => Pieces::Solid,
        Dash::Dashed => {
            let (on, off) = ((width * 3.0 + 2.0) * pattern, (width * 2.0 + 2.0) * pattern);
            let n = ((long + off) / (on + off)).round().max(1.0);
            let k = long / (n * on + (n - 1.0) * off);
            Pieces::Dashes((0..n as usize).map(|i| i as f32 * (on + off) * k).map(|from| shaft.piece(from, from + on * k)).collect())
        }
        Dash::Dotted => {
            let n = (long / ((width * 2.0 + 1.5) * pattern)).round().max(1.0);
            Pieces::Dots((0..=n as usize).map(|i| shaft.along(long * i as f32 / n)).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::STROKES;

    use super::super::text_layout::Row;

    /// A text 60 wide and 20 high, as a layout would give it.
    fn named(mut s: Shape, side: Side, place: Place, turned: bool) -> Shape {
        let layout = Arc::new(Layout { width: 60.0, height: 20.0, rows: Vec::<Row>::new() });
        s.label = Label { text: "order".into(), md: false, look: LabelLook { side, place, turn: turned, ..LabelLook::default() }, em: 16.0, layout };
        s
    }

    fn straight(a: PtF, b: PtF) -> Shape {
        shape(a, b, &[], Route::Straight)
    }

    #[test]
    fn a_text_stands_wholly_beside_a_level_line_above_and_below_and_on_it() {
        let s = straight((0., 100.), (300., 100.));
        let above = named(s.clone(), Side::Above, Place::Centre, false).place_label(4.0);
        assert_eq!((above.centre.0, above.angle, above.steep), (150., 0., false));
        assert!(above.centre.1 + 10.0 < 98.0 && above.centre.1 > 70.0, "{above:?}");
        let below = named(s.clone(), Side::Below, Place::Centre, false).place_label(4.0);
        assert!(below.centre.1 - 10.0 > 102.0, "{below:?}");
        let on = named(s, Side::On, Place::Centre, false).place_label(4.0);
        assert_eq!((on.centre, on.side), ((150., 100.), Side::On));
    }

    #[test]
    fn above_is_left_of_a_vertical_line_and_of_a_steep_one_falling_either_way() {
        for (a, b) in [((100., 0.), (100., 300.)), ((100., 300.), (100., 0.)), ((100., 0.), (160., 300.)), ((160., 0.), (100., 300.))] {
            let above = named(straight(a, b), Side::Above, Place::Centre, false).place_label(4.0);
            let below = named(straight(a, b), Side::Below, Place::Centre, false).place_label(4.0);
            let middle = (a.0 + b.0) / 2.0;
            assert!(above.steep && above.centre.0 < middle - 30.0, "{a:?} {b:?}: {above:?}");
            assert!(below.centre.0 > middle + 30.0, "{a:?} {b:?}: {below:?}");
        }
    }

    #[test]
    fn a_turned_text_is_never_upside_down_and_reads_upwards_on_a_vertical_line() {
        let angle = |a, b| named(straight(a, b), Side::Above, Place::Centre, true).place_label(4.0).angle.to_degrees();
        assert!((angle((0., 0.), (173.2, 100.)) - 30.0).abs() < 0.1);
        assert!((angle((173.2, 100.), (0., 0.)) - 30.0).abs() < 0.1, "leftwards reads left to right");
        assert!((angle((0., 0.), (0., 200.)) + 90.0).abs() < 0.1);
        assert!((angle((0., 200.), (0., 0.)) + 90.0).abs() < 0.1);
        assert_eq!(angle((200., 50.), (0., 50.)), 0.0);
        // its box is clear of the line, half its height and the gap away
        let at = named(straight((0., 0.), (173.2, 100.)), Side::Above, Place::Centre, true).place_label(4.0);
        let away = dist_to_segment(at.centre, (0., 0.), (173.2, 100.));
        assert!(away > 12.0 && away < 22.0, "{away}");
        assert!(at.centre.1 < 50.0, "above");
    }

    #[test]
    fn left_and_right_are_near_their_end_whichever_way_the_line_was_drawn() {
        for (a, b) in [((0., 0.), (300., 0.)), ((300., 0.), (0., 0.))] {
            let left = named(straight(a, b), Side::Above, Place::Left, false).place_label(4.0).centre.0;
            let right = named(straight(a, b), Side::Above, Place::Right, false).place_label(4.0).centre.0;
            assert!(left > 30.0 && left < 70.0 && right > 230.0 && right < 270.0, "{left} {right}");
            // (inside the arrow's head)
            let mut arrow = straight(a, b);
            arrow.look.end = End::Arrow;
            let near = named(arrow, Side::Above, if b.0 > a.0 { Place::Right } else { Place::Left }, false).place_label(4.0);
            assert!((near.centre.0 - b.0).abs() >= 30.0 + 21.6, "{near:?}");
        }
        // mostly up and down: left is the lower end
        let down = named(straight((0., 0.), (50., 300.)), Side::Above, Place::Left, false).place_label(4.0);
        assert!(down.along > down.length / 2.0);
        // (right stays next to its end when that is dragged further out)
        let far = named(straight((0., 0.), (600., 0.)), Side::Above, Place::Right, false).place_label(4.0);
        assert!((600.0 - far.centre.0 - (300.0 - 261.0)).abs() < 10.0, "{far:?}");
        // a share is a share of the way
        assert_eq!(named(straight((0., 0.), (300., 0.)), Side::Above, Place::At(0.25), false).place_label(4.0).centre.0, 75.0);
    }

    #[test]
    fn the_side_and_place_of_elbows_and_curves_are_judged_where_the_text_is() {
        // an elbow's middle segment is vertical: its middle is there
        let at = named(shape((0., 0.), (300., 200.), &[], Route::Elbow), Side::Above, Place::Centre, true).place_label(4.0);
        assert!(at.steep && at.centre.0 < 150.0 && (at.angle.to_degrees() + 90.0).abs() < 0.1, "{at:?}");
        // a bow: level in its middle, and a wide text under it keeps clear of its curving sides
        let bow = shape((0., 200.), (300., 200.), &[(150., 100.)], Route::Curved);
        for side in [Side::Above, Side::Below] {
            let s = named(bow.clone(), side, Place::Centre, false);
            let at = s.place_label(4.0);
            assert!(!at.steep);
            assert!(s.course().iter().all(|p| !at.contains(*p, 2.0)), "{side:?}: {at:?}");
        }
    }

    #[test]
    fn a_bend_or_a_tight_curve_never_runs_through_the_text_beside_it() {
        // a V and an inverted V (a level line whose middle was dragged), a hump and a dip of a curve
        for (route, bend) in [(Route::Straight, (150., 260.)), (Route::Straight, (150., 140.)), (Route::Curved, (150., 130.)), (Route::Curved, (150., 270.))] {
            for (side, turned) in [(Side::Above, false), (Side::Below, false), (Side::Above, true), (Side::Below, true)] {
                let s = named(shape((0., 200.), (300., 200.), &[bend], route), side, Place::Centre, turned);
                let at = s.place_label(4.0);
                let crosses = s.course().windows(2).any(|w| share_inside(w[0], w[1], at.centre, at.angle, (at.w / 2.0 + 2.0, at.h / 2.0 + 2.0)).is_some());
                assert!(!crosses, "{route:?} {bend:?} {side:?} {turned}: {at:?}");
                assert!(dist(at.centre, bend) < 90.0, "not thrown away: {at:?}");
            }
        }
    }

    #[test]
    fn a_line_leaves_a_gap_for_a_text_on_it_and_none_where_there_is_no_room() {
        let mut line = straight((0., 100.), (300., 100.));
        line.look.end = End::Arrow;
        let s = named(line.clone(), Side::On, Place::Centre, false);
        let Pieces::Cut(parts) = drawn(&s, 4.0).pieces else { panic!() };
        assert_eq!(parts.len(), 2);
        assert!(parts[0][parts[0].len() - 1].0 < 120.0 && parts[1][0].0 > 180.0, "{parts:?}");
        assert_eq!(drawn(&s, 4.0).heads, drawn(&line, 4.0).heads, "the ends stay whole");
        assert_eq!(drawn(&s, 4.0).shaft, drawn(&line, 4.0).shaft);
        for dash in [Dash::Dashed, Dash::Dotted] {
            let mut s = s.clone();
            s.look.dash = dash;
            let at = s.place_label(4.0);
            let points: Vec<PtF> = match drawn(&s, 4.0).pieces {
                Pieces::Dashes(v) => v.concat(),
                Pieces::Dots(v) => v,
                other => panic!("{other:?}"),
            };
            assert!(points.len() > 4 && points.iter().all(|p| !at.contains(*p, 1.0)), "{dash:?}: {points:?}");
        }
        // dragged towards an end it stays on the line, between the ends
        let near = named(line, Side::On, Place::At(1.0), false).place_label(4.0);
        assert!(near.side == Side::On && near.centre.0 < 300.0 - 21.0 - 30.0, "{near:?}");
        // too short: above, and no gap, until there is room
        let short = named(straight((0., 100.), (60., 100.)), Side::On, Place::Centre, false);
        assert_eq!(short.place_label(4.0).side, Side::Above);
        assert_eq!(drawn(&short, 4.0).pieces, Pieces::Solid);
        assert_eq!(short.label.look.side, Side::On, "the choice stays");
        let mut longer = short;
        longer.b = (200., 100.);
        assert_eq!(longer.place_label(4.0).side, Side::On);
    }

    #[test]
    fn a_turned_text_is_picked_where_it_stands() {
        let s = named(straight((0., 0.), (173.2, 100.)), Side::Above, Place::Centre, true);
        let at = s.place_label(4.0);
        let along = turn((at.centre.0 + 28.0, at.centre.1), at.centre, at.angle);
        assert!(s.hit(along, 4.0, 2.0));
        assert!(!s.hit((at.centre.0 + 28.0, at.centre.1 - 12.0), 4.0, 2.0));
    }

    fn shape(a: PtF, b: PtF, bends: &[PtF], route: Route) -> Shape {
        Shape { bends: bends.to_vec(), ..Shape::new(a, b, Look { route, ..Look::default() }) }
    }

    fn with(mut s: Shape, choices: &[Choice]) -> Shape {
        s.look = choices.iter().fold(s.look, |l, c| l.with(*c));
        s
    }

    fn close(a: PtF, b: PtF) -> bool {
        dist(a, b) < 0.05
    }

    #[test]
    fn an_arrow_starts_out_with_its_head_and_a_line_with_nothing() {
        assert_eq!(Look::of(Tool::Arrow), Look { route: Route::Straight, dash: Dash::Solid, start: End::None, end: End::Arrow });
        assert_eq!(Look::of(Tool::Line), Look { route: Route::Straight, dash: Dash::Solid, start: End::None, end: End::None });
        assert!(Look::of(Tool::Arrow).has(Choice::End(End::Arrow)) && !Look::of(Tool::Line).has(Choice::End(End::Arrow)));
    }

    #[test]
    fn a_straight_line_runs_through_its_bends() {
        assert_eq!(shape((0., 0.), (90., 0.), &[(30., 20.), (60., -20.)], Route::Straight).course(), [(0., 0.), (30., 20.), (60., -20.), (90., 0.)]);
    }

    #[test]
    fn an_elbow_goes_along_the_longer_distance_first_and_steps_halfway_or_where_it_was_put() {
        let s = shape((100., 100.), (300., 200.), &[], Route::Elbow);
        assert_eq!(s.course(), [(100., 100.), (200., 100.), (200., 200.), (300., 200.)]);
        assert_eq!(s.handles(1.0), [(Grip::Middle, (200., 150.))]);
        let moved = s.bent(Grip::Middle, (250., 130.));
        assert_eq!(moved.course(), [(100., 100.), (250., 100.), (250., 200.), (300., 200.)]);
        assert_eq!(moved.bent(Grip::Middle, (220., 130.)).bends.len(), 1, "moved again, not a second one");
        assert_eq!(shape((100., 100.), (150., 300.), &[], Route::Elbow).course(), [(100., 100.), (100., 200.), (150., 200.), (150., 300.)]);
        // on one line: straight, with nothing to drag, whatever it was bent to before
        let level = shape((100., 100.), (300., 100.), &[(250., 130.)], Route::Elbow);
        assert_eq!(level.course(), [(100., 100.), (300., 100.)]);
        assert!(level.handles(1.0).is_empty());
        // the middle segment at the very end: no segment without a length
        assert_eq!(s.bent(Grip::Middle, (300., 0.)).course(), [(100., 100.), (300., 100.), (300., 200.)]);
    }

    #[test]
    fn a_curve_passes_through_every_bend_without_a_corner_in_short_pieces() {
        let bends = [(120., 40.), (200., 180.), (260., 60.)];
        let c = shape((10., 100.), (400., 100.), &bends, Route::Curved).course();
        for p in [(10., 100.), bends[0], bends[1], bends[2], (400., 100.)] {
            assert!(c.iter().any(|q| close(*q, p)), "{p:?}");
        }
        for w in c.windows(3) {
            let turn = ((w[2].1 - w[1].1).atan2(w[2].0 - w[1].0) - (w[1].1 - w[0].1).atan2(w[1].0 - w[0].0)).abs();
            assert!(turn.min(std::f32::consts::TAU - turn) < 0.25, "a corner at {:?}", w[1]);
            assert!(dist(w[0], w[1]) <= 3.5, "{} px", dist(w[0], w[1]));
        }
    }

    #[test]
    fn a_curve_without_bends_bows_upwards_for_a_line_drawn_to_the_right() {
        let s = shape((0., 100.), (200., 100.), &[], Route::Curved);
        let top = s.course().iter().map(|p| p.1).fold(f32::MAX, f32::min);
        assert!((top - 60.).abs() < 1.0, "{top}");
        // its handle stands on it, and bending it there changes nothing yet
        let handles = s.handles(1.0);
        assert_eq!(handles, [(Grip::NewBend(0), (100., 60.))]);
        let bent = s.bent(handles[0].0, handles[0].1);
        assert_eq!((bent.course(), bent.bends.len()), (s.course(), 1));
    }

    #[test]
    fn a_line_has_a_lighter_handle_on_every_part_that_is_long_enough() {
        let s = shape((0., 0.), (200., 0.), &[(100., 50.), (110., 50.)], Route::Straight);
        let kinds: Vec<Grip> = s.handles(1.0).into_iter().map(|h| h.0).collect();
        assert_eq!(kinds, [Grip::Bend(0), Grip::Bend(1), Grip::NewBend(0), Grip::NewBend(2)], "none on the ten pixels in the middle");
        // four times closer the same ten pixels are forty on the screen
        assert_eq!(s.handles(0.25).len(), 5);
        let bent = s.bent(Grip::NewBend(2), (150., 90.));
        assert_eq!(bent.bends, [(100., 50.), (110., 50.), (150., 90.)]);
        assert!(shape((0., 0.), (30., 0.), &[], Route::Curved).handles(1.0).is_empty());
    }

    #[test]
    fn no_stroke_lies_inside_a_hollow_end() {
        // (the three sizes at 100 % and at 150 %)
        for (end, w) in [End::Triangle, End::HollowDiamond].into_iter().flat_map(|end| STROKES.into_iter().flat_map(move |w| [(end, w), (end, w * 1.5)])) {
            for dash in Dash::ALL {
                // (the last: a corner three pixels before the tip, so that the line comes in through the outline's side)
                for s in [
                    shape((0., 0.), (200., 0.), &[], Route::Straight),
                    shape((0., 0.), (200., 90.), &[(90., 5.)], Route::Curved),
                    shape((0., 0.), (200., 90.), &[(197., 0.)], Route::Elbow),
                ] {
                    let d = drawn(&with(s, &[Choice::End(end), Choice::Dash(dash)]), w);
                    let Head::Hollow(outline) = &d.heads[0] else { panic!() };
                    let tip = d.shaft[d.shaft.len() - 1];
                    let reach = if dash == Dash::Dashed { 0.0 } else { w / 2.0 };
                    let gap = (0..outline.len()).map(|i| dist_to_segment(tip, outline[i], outline[(i + 1) % outline.len()])).fold(f32::MAX, f32::min);
                    assert!(!d.shaft.windows(2).any(|w| inside(outline, mix(w[0], w[1], 0.5))), "{end:?} {dash:?}");
                    assert!(gap <= reach + 1.0, "{end:?} {dash:?}: {gap} px between the line and its end");
                }
            }
        }
    }

    #[test]
    fn the_head_of_a_curve_follows_its_chord_and_that_of_an_elbow_its_last_segment() {
        let s = with(shape((0., 200.), (200., 0.), &[(190., 120.)], Route::Curved), &[Choice::End(End::Arrow)]);
        let Head::Filled(v) = &drawn(&s, 4.0).heads[0] else { panic!() };
        let base = mix(v[1], v[2], 0.5);
        assert!(s.course().windows(2).any(|w| dist_to_segment(base, w[0], w[1]) < 0.2), "the middle of its base is on the curve");
        assert!(base.1 > 15.0, "it comes from below: {base:?}");
        let s = with(shape((0., 0.), (200., 90.), &[], Route::Elbow), &[Choice::End(End::Arrow)]);
        let Head::Filled(v) = &drawn(&s, 4.0).heads[0] else { panic!() };
        assert!(close(mix(v[1], v[2], 0.5), (200. - 21.6, 90.)));
    }

    #[test]
    fn a_bar_stands_across_the_line_exactly_at_its_ends() {
        let s = with(shape((0., 0.), (200., 0.), &[], Route::Straight), &[Choice::Start(End::Bar), Choice::End(End::Bar)]);
        let d = drawn(&s, 4.0);
        assert_eq!((d.shaft[0], d.shaft[1]), ((0., 0.), (200., 0.)), "the line runs up to them");
        for (h, x) in d.heads.iter().zip([0., 200.]) {
            let Head::Open(v) = h else { panic!() };
            assert!(close(mix(v[0], v[1], 0.5), (x, 0.)) && v.iter().all(|p| p.0 == x) && dist(v[0], v[1]) > 15.0, "{v:?}");
        }
    }

    #[test]
    fn two_ends_on_a_short_line_shrink_and_do_not_overlap() {
        let s = with(shape((0., 0.), (20., 0.), &[], Route::Straight), &[Choice::Start(End::Arrow), Choice::End(End::Arrow)]);
        let d = drawn(&s, 4.0);
        let base = |h: &Head| if let Head::Filled(v) = h { v[1].0 } else { panic!() };
        assert!(base(&d.heads[0]) + rim(4.0) / 2.0 < base(&d.heads[1]) - rim(4.0) / 2.0);
    }

    #[test]
    fn dashes_run_on_around_a_corner_evenly_and_keep_their_gaps_in_every_size() {
        for w in STROKES.into_iter().flat_map(|w| [w, w * 1.5]) {
            let s = with(shape((0., 0.), (300., 200.), &[], Route::Elbow), &[Choice::Dash(Dash::Dashed)]);
            let Pieces::Dashes(v) = drawn(&s, w).pieces else { panic!() };
            let first = length(&v[0]);
            assert!(v.iter().all(|d| (length(d) - first).abs() < 0.05), "all as long, also those around a corner");
            assert!(v.iter().any(|d| d.len() > 2), "one goes around a corner");
            assert!(close(v[0][0], (0., 0.)) && close(*v[v.len() - 1].last().unwrap(), (300., 200.)), "it begins and ends with a dash");
            assert!((first / (w * 3.0 + 2.0) - 1.0).abs() < 0.2);
            let s = with(s, &[Choice::Dash(Dash::Dotted)]);
            let Pieces::Dots(v) = drawn(&s, w).pieces else { panic!() };
            assert!(v.windows(2).all(|p| dist(p[0], p[1]) > w * 1.35), "a gap between the dots at {w}");
        }
    }

    #[test]
    fn a_bow_is_hit_on_its_line_and_its_ends_and_not_where_a_straight_line_would_run() {
        let s = with(shape((0., 200.), (300., 200.), &[(150., 20.)], Route::Curved), &[Choice::End(End::HollowDiamond)]);
        assert!(s.hit((150., 22.), 4.0, 6.0));
        assert!(!s.hit((150., 200.), 4.0, 6.0) && !s.hit((150., 120.), 4.0, 6.0));
        let Head::Hollow(v) = &drawn(&s, 4.0).heads[0] else { panic!() };
        assert!(s.hit(mix(v[0], v[2], 0.5), 4.0, 0.0), "inside the hollow end");
    }

    #[test]
    fn nothing_is_drawn_at_infinity_when_points_lie_on_each_other() {
        let p = (50., 50.);
        for bends in [vec![], vec![p], vec![p, p], vec![(80., 50.), (80., 50.)], vec![(80., 90.), p]] {
            for b in [p, (51., 50.), (200., 50.), (50., 50.4)] {
                for route in Route::ALL {
                    for dash in Dash::ALL {
                        for end in End::ALL {
                            let s = with(shape(p, b, &bends, route), &[Choice::Dash(dash), Choice::Start(end), Choice::End(end)]);
                            let d = drawn(&s, 4.0);
                            let mut all = d.shaft.clone();
                            match &d.pieces {
                                Pieces::Solid => {}
                                Pieces::Cut(v) => all.extend(v.iter().flatten()),
                                Pieces::Dashes(v) => all.extend(v.iter().flatten()),
                                Pieces::Dots(v) => all.extend(v),
                            }
                            for h in &d.heads {
                                match h {
                                    Head::Filled(v) | Head::Hollow(v) | Head::Open(v) => all.extend(v),
                                    Head::Disc(c, r) => all.extend([*c, (*r, *r)]),
                                }
                            }
                            all.extend(s.handles(1.0).iter().map(|h| h.1));
                            assert!(all.iter().all(|q| q.0.is_finite() && q.1.is_finite() && q.0.abs() < 1000. && q.1.abs() < 1000.), "{s:?}: {d:?}");
                        }
                    }
                }
            }
        }
    }
}
