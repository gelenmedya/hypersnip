//! A rectangle, an ellipse or a shape and how it looks, pure: its outline, the pieces of its border, its pattern and its turning,
//! as plain geometry in the picture's pixels. The screen, the file, the hit test, the background fills and the small pictures of the
//! options and the picker all read it from here, so that they cannot disagree.
//!
//! Everything is built upright in its box and clipped there, and turned around the box's middle as the last step. So the pattern
//! moves and turns with it. The outline of anything but a rectangle comes from `shapes.rs`.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::line::{self, Dash, Pieces};
use super::model::{Color, FRect, Handle, PtF, Tool, dist_to_segment, resize_rect};
use super::shapes::{self, Form, Geometry};
use super::text_layout::{Align, Layout, TextFont};
use std::sync::Arc;

/// What lies inside a rectangle (`Tool::Fill` and `Kind::Fill` mean other things). The styles and their names are Rough.js's, drawn
/// regular.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Hachure,
    Solid,
    Zigzag,
    CrossHatch,
    Dots,
    Sunburst,
    Dashed,
    ZigzagLine,
}

impl Pattern {
    /// The order of the options.
    pub const ALL: [Pattern; 8] = [Pattern::Hachure, Pattern::Solid, Pattern::Zigzag, Pattern::CrossHatch, Pattern::Dots, Pattern::Sunburst, Pattern::Dashed, Pattern::ZigzagLine];
}

/// The corner radii the options offer, in units of `Doc::unit`.
pub const CORNERS: [f32; 3] = [0.0, 10.0, 24.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxLook {
    /// The border's.
    pub dash: Dash,
    /// The corners' radius as it was chosen, picture pixels. Limited only when drawn, so that shrinking loses nothing.
    pub radius: f32,
    pub pattern: Option<Pattern>,
    /// The pattern's colour; `None`: the border's.
    pub paint: Option<Color>,
    /// The background colour: evenly under the pattern, whether there is one or not.
    pub ground: Option<Color>,
    /// Of the whole rectangle, in percent, [`OPACITY_MIN`] to 100.
    pub opacity: u8,
    /// Where the text stands, across and down.
    pub ha: Align,
    pub va: Align,
    pub size: TextSize,
    pub font: TextFont,
}

impl Default for BoxLook {
    fn default() -> BoxLook {
        BoxLook { dash: Dash::Solid, radius: 0.0, pattern: None, paint: None, ground: None, opacity: 100, ha: Align::Middle, va: Align::Middle, size: TextSize::M, font: TextFont::Normal }
    }
}

/// The text's em in the four sizes, in units of `Doc::unit`.
pub const BOX_TEXT_PX: [f32; 4] = [16.0, 22.0, 32.0, 44.0];
/// Between the border and the text, in em.
const MARGIN: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextSize {
    S,
    #[default]
    M,
    L,
    XL,
}

impl TextSize {
    pub const ALL: [TextSize; 4] = [TextSize::S, TextSize::M, TextSize::L, TextSize::XL];

    pub fn em(self, unit: f32) -> f32 {
        BOX_TEXT_PX[self as usize] * unit
    }
}

pub const OPACITY_MIN: u8 = 10;
pub const OPACITY_STEP: u8 = 10;

/// One choice of the rectangle options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxChoice {
    Dash(Dash),
    /// One of [`CORNERS`].
    Corners(usize),
    Pattern(Option<Pattern>),
    Paint(Option<Color>),
    Ground(Option<Color>),
    Opacity(u8),
    Across(Align),
    Down(Align),
    Size(TextSize),
    Font(TextFont),
}

impl BoxLook {
    /// `unit`: `Doc::unit`, which the corner sizes are multiples of.
    pub fn with(self, choice: BoxChoice, unit: f32) -> BoxLook {
        match choice {
            BoxChoice::Dash(dash) => BoxLook { dash, ..self },
            BoxChoice::Corners(i) => BoxLook { radius: CORNERS[i.min(CORNERS.len() - 1)] * unit, ..self },
            BoxChoice::Pattern(pattern) => BoxLook { pattern, ..self },
            // (a colour without a pattern would show nothing)
            BoxChoice::Paint(paint) => BoxLook { paint, pattern: Some(self.pattern.unwrap_or(Pattern::Hachure)), ..self },
            // (seen alone, so no pattern is turned on)
            BoxChoice::Ground(ground) => BoxLook { ground, ..self },
            BoxChoice::Opacity(o) => BoxLook { opacity: o.clamp(OPACITY_MIN, 100), ..self },
            BoxChoice::Across(ha) => BoxLook { ha, ..self },
            BoxChoice::Down(va) => BoxLook { va, ..self },
            BoxChoice::Size(size) => BoxLook { size, ..self },
            BoxChoice::Font(font) => BoxLook { font, ..self },
        }
    }

    /// Whether the choice is the one made, for the mark in the options.
    pub fn has(self, choice: BoxChoice, unit: f32) -> bool {
        match choice {
            BoxChoice::Paint(paint) => self.paint == paint,
            _ => self.with(choice, unit) == self,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Boxed {
    /// The tool that drew it: whose choices it takes and changes. The form does not tell it (a Process shape is a rectangle).
    pub tool: Tool,
    pub form: Form,
    /// A call-out's tip, from the middle of the box, upright: moving and turning then need nothing.
    pub tip: Option<PtF>,
    /// The upright box around the middle.
    pub r: FRect,
    /// How far it is turned around its middle, clockwise, in radians.
    pub angle: f32,
    pub look: BoxLook,
    /// The text typed into it, its em in picture pixels (from `look.size`), and whether it reads markdown.
    pub text: String,
    pub em: f32,
    pub md: bool,
    /// Derived from the text, the look and the width (see `Item::relayout`), from the top-left of [`Boxed::inner`]'s block.
    pub layout: Arc<Layout>,
}

/// Pattern lines and dots are never more than about this many: a very large rectangle gets a wider pattern rather than a slow one.
const MAX_LINES: f32 = 400.0;
const MAX_DOTS: f32 = 4000.0;
const MAX_POINTS: f32 = 8000.0;

/// The pattern inside a rectangle.
#[derive(Clone, Debug, PartialEq)]
pub enum Inside {
    /// The whole inside: the closed outlines, filled by the nonzero rule.
    Area(Vec<Vec<PtF>>),
    /// Lines of `width` with round ends.
    Lines { lines: Vec<Vec<PtF>>, width: f32 },
    /// Discs of radius `r`.
    Dots { at: Vec<PtF>, r: f32 },
}

impl Boxed {
    /// A rectangle of the Rectangle tool.
    pub fn new(r: FRect) -> Boxed {
        Boxed::of(Tool::Rect, Form::Rect, r)
    }

    pub fn of(tool: Tool, form: Form, r: FRect) -> Boxed {
        Boxed { tool, form, tip: None, r, angle: 0.0, look: BoxLook::default(), text: String::new(), em: TextSize::M.em(1.0), md: false, layout: Arc::default() }
    }

    /// Whether it is the rectangle or the ellipse as it always was, which keeps today's drawing calls: its pixels in the file must
    /// not change.
    pub fn is_plain(&self) -> bool {
        matches!(self.form, Form::Rect | Form::Ellipse) && self.angle == 0.0 && self.radius() == 0.0 && self.look.dash == Dash::Solid && !self.filled()
    }

    /// Whether it has anything inside: it is picked there too.
    pub fn filled(&self) -> bool {
        self.look.pattern.is_some() || self.look.ground.is_some()
    }

    /// Whether nothing shows through its inside (at full opacity).
    pub fn solid(&self) -> bool {
        self.look.pattern == Some(Pattern::Solid) || self.look.ground.is_some()
    }

    /// Whether it is one picture on the screen and in the file, for what the toolkit cannot do: fade several shapes as one (alpha
    /// on each would darken where they overlap), turn letters, and draw an edge around them.
    pub fn as_picture(&self) -> bool {
        self.look.opacity < 100 || (self.has_text() && (self.angle != 0.0 || self.edged()))
    }

    pub fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// Whether the letters get a thin edge: over an open pattern, which runs behind them.
    pub fn edged(&self) -> bool {
        self.look.pattern.is_some_and(|p| p != Pattern::Solid)
    }

    /// The letters' colour on a rectangle whose border is `color`: black or white where what is solid under them has that same
    /// colour (a solid fill, else the background colour).
    pub fn ink(&self, color: Color) -> Color {
        let under = if self.look.pattern == Some(Pattern::Solid) { Some(self.look.paint.unwrap_or(color)) } else { self.look.ground };
        if under == Some(color) { color.contrast() } else { color }
    }

    /// Where the text stands inside the upright box, for a border of `width`: within the form's text box and a margin.
    pub fn inner(&self, width: f32) -> FRect {
        let by = width / 2.0 + self.em * MARGIN;
        let text = if self.form == Form::Rect { self.r } else { self.geometry().text };
        // (a box too narrow for one letter keeps room for one)
        let (mx, w) = ((text.l + text.r) / 2.0, (text.width() - 2.0 * by).max(self.em));
        FRect { l: mx - w / 2.0, t: text.t + by, r: mx + w / 2.0, b: text.b - by }
    }

    /// The top-left the layout is drawn at, upright, on whole pixels as in the file. Text higher than the box reaches past the side
    /// away from its alignment, or past both.
    pub fn text_origin(&self, width: f32) -> PtF {
        let inner = self.inner(width);
        (inner.l.round(), (inner.t + (inner.height() - self.layout.height) * self.look.va.share()).round())
    }

    /// The upright box around the letters; `None` without any.
    pub fn text_box(&self, width: f32) -> Option<FRect> {
        if !self.has_text() {
            return None;
        }
        let origin = self.text_origin(width);
        let runs = || self.layout.rows.iter().flat_map(|r| &r.runs).filter(|r| !r.text.trim().is_empty());
        let (l, r) = runs().fold((f32::MAX, f32::MIN), |(l, r), run| (l.min(run.x), r.max(run.x + run.width())));
        (r > l).then(|| FRect { l: origin.0 + l, t: origin.1, r: origin.0 + r, b: origin.1 + self.layout.height })
    }

    /// The box around everything it paints besides the stroke: the turned outline and the turned text.
    pub fn extent(&self, width: f32) -> FRect {
        let around = self.around();
        let Some(t) = self.text_box(width) else { return around };
        // (a little more, for letters that lean or hang out)
        let t = t.inflate(self.em * 0.5);
        [(t.l, t.t), (t.r, t.t), (t.r, t.b), (t.l, t.b)].into_iter().map(|p| self.to_picture(p)).fold(around, |a, p| a.union(&FRect::from_pts(p, p)))
    }

    /// The corners' radius as it is drawn: at most half the shorter side. Only a rectangle has corners to round.
    pub fn radius(&self) -> f32 {
        if self.form != Form::Rect {
            return 0.0;
        }
        self.look.radius.min(self.r.width() / 2.0).min(self.r.height() / 2.0).max(0.0)
    }

    pub fn middle(&self) -> PtF {
        ((self.r.l + self.r.r) / 2.0, (self.r.t + self.r.b) / 2.0)
    }

    /// Resized by the handle `h` dragged to `p` (picture): along its own sides, the opposite side or corner staying where it is.
    pub fn resized(&self, h: Handle, p: PtF, square: bool) -> Boxed {
        let mut out = Boxed { r: resize_rect(self.r, h, self.to_local(p), square), ..self.clone() };
        if self.angle != 0.0 {
            let r = self.r;
            let (mx, my) = self.middle();
            let anchor = match h {
                Handle::N => (mx, r.b),
                Handle::S => (mx, r.t),
                Handle::E => (r.l, my),
                Handle::W => (r.r, my),
                Handle::NE => (r.l, r.b),
                Handle::NW => (r.r, r.b),
                Handle::SE => (r.l, r.t),
                Handle::SW => (r.r, r.t),
            };
            // (the middle it turns around has moved: shift it until the anchor is back)
            let (was, now) = (self.to_picture(anchor), out.to_picture(anchor));
            out.r = out.r.translate((was.0 - now.0, was.1 - now.1));
        }
        // (a tip stays on its spot of the picture)
        if let Some(tip) = self.tip_at() {
            out = out.with_tip(tip);
        }
        out
    }

    pub fn translate(&self, d: PtF) -> Boxed {
        Boxed { r: self.r.translate(d), ..self.clone() }
    }

    /// Where the tip is in the picture.
    pub fn tip_at(&self) -> Option<PtF> {
        let m = self.middle();
        self.tip.map(|t| self.to_picture((m.0 + t.0, m.1 + t.1)))
    }

    /// With the tip at `p` of the picture.
    pub fn with_tip(&self, p: PtF) -> Boxed {
        let (m, p) = (self.middle(), self.to_local(p));
        Boxed { tip: Some((p.0 - m.0, p.1 - m.1)), ..self.clone() }
    }

    /// A point of the upright box as it stands in the picture.
    pub fn to_picture(&self, p: PtF) -> PtF {
        turn(p, self.middle(), self.angle)
    }

    /// A point of the picture, as the upright box sees it.
    pub fn to_local(&self, p: PtF) -> PtF {
        turn(p, self.middle(), -self.angle)
    }

    fn turned(&self, points: Vec<PtF>) -> Vec<PtF> {
        if self.angle == 0.0 { points } else { points.into_iter().map(|p| self.to_picture(p)).collect() }
    }

    /// What it is made of, upright, in the picture's pixels.
    pub fn geometry(&self) -> Geometry {
        if self.form == Form::Rect {
            return Geometry { rings: vec![self.upright()], lines: Vec::new(), body: None, text: self.r, border: true };
        }
        let (l, t, w, h) = (self.r.l, self.r.t, self.r.width(), self.r.height());
        let mut g = shapes::form(self.form, w, h, self.tip.map(|p| (p.0 + w / 2.0, p.1 + h / 2.0)));
        for p in g.rings.iter_mut().chain(g.lines.iter_mut()).chain(g.body.iter_mut()).flatten() {
            *p = (p.0 + l, p.1 + t);
        }
        g.text = g.text.translate((l, t));
        g
    }

    /// The upright rounded rectangle, clockwise from the top edge's left end, not repeating its first point.
    fn upright(&self) -> Vec<PtF> {
        let (r, rad) = (self.r, self.radius());
        if rad <= 0.0 {
            return vec![(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)];
        }
        // (pieces of about two pixels, and never fewer than a corner needs to look round)
        let n = ((rad * FRAC_PI_2 / 2.0).ceil() as usize).clamp(6, 48);
        let mut out = Vec::with_capacity(4 * (n + 1));
        for (i, c) in [(r.r - rad, r.t + rad), (r.r - rad, r.b - rad), (r.l + rad, r.b - rad), (r.l + rad, r.t + rad)].into_iter().enumerate() {
            let from = (i as f32 - 1.0) * FRAC_PI_2;
            out.extend((0..=n).map(|k| {
                let a = from + k as f32 / n as f32 * FRAC_PI_2;
                (c.0 + rad * a.cos(), c.1 + rad * a.sin())
            }));
        }
        out.dedup_by(|a, b| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        out
    }

    /// The main outline's middle line in the picture, closed (the first point is not repeated).
    pub fn outline(&self) -> Vec<PtF> {
        let mut rings = self.geometry().rings;
        self.turned(rings.swap_remove(0))
    }

    /// The same with the first point repeated at the end.
    pub fn closed_outline(&self) -> Vec<PtF> {
        closed(self.outline())
    }

    /// What the border is drawn along, in the picture: the closed outlines (none for a call-out without a border) and the open
    /// lines.
    pub fn edges(&self) -> (Vec<Vec<PtF>>, Vec<Vec<PtF>>) {
        let g = self.geometry();
        let rings = if g.border { g.rings } else { Vec::new() };
        (rings.into_iter().map(|r| self.turned(r)).collect(), g.lines.into_iter().map(|l| self.turned(l)).collect())
    }

    /// The border's dashes or dots; [`Pieces::Solid`]: [`Boxed::edges`] whole.
    pub fn border(&self, width: f32) -> Pieces {
        let (rings, lines) = self.edges();
        match self.look.dash {
            Dash::Solid => Pieces::Solid,
            Dash::Dotted => {
                let mut out = Vec::new();
                for (ring, is_ring) in rings.into_iter().map(|r| (closed(r), true)).chain(lines.into_iter().map(|l| (l, false))) {
                    if let Pieces::Dots(mut v) = line::pieces(&ring, Dash::Dotted, width, 1.0) {
                        // (a dot at the start only: a closed outline's end is its beginning)
                        if is_ring {
                            v.pop();
                        }
                        out.extend(v);
                    }
                }
                Pieces::Dots(out)
            }
            Dash::Dashed => {
                let mut out = Vec::new();
                let (on, off) = (width * 3.0 + 2.0, width * 2.0 + 2.0);
                // (the last dash is to end a gap before the first begins: cut as a line, which starts and ends on a dash, the two
                // would be one long one)
                for outline in rings.into_iter().map(closed) {
                    let long: f32 = outline.windows(2).map(|w| dist(w[0], w[1])).sum();
                    let n = (long / (on + off)).round().max(1.0);
                    let k = long / (n * (on + off));
                    out.extend((0..n as usize).map(|i| along(&outline, i as f32 * (on + off) * k, (i as f32 * (on + off) + on) * k)));
                }
                for l in lines {
                    if let Pieces::Dashes(v) = line::pieces(&l, Dash::Dashed, width, 1.0) {
                        out.extend(v);
                    }
                }
                Pieces::Dashes(out)
            }
        }
    }

    /// The outlines the background colour is painted in, none without one.
    pub fn ground_area(&self) -> Option<(Vec<Vec<PtF>>, Color)> {
        let ground = self.look.ground?;
        Some((self.geometry().rings.into_iter().map(|r| self.turned(r)).collect(), ground))
    }

    /// The width of the pattern's lines for a border of `width`.
    pub fn pattern_width(width: f32) -> f32 {
        (width / 2.0).max(1.5)
    }

    /// The pattern, none when none is chosen.
    pub fn inside(&self, width: f32) -> Option<Inside> {
        let pattern = self.look.pattern?;
        let rings = self.geometry().rings;
        // (all of what is filled, a call-out's tail too)
        let r = if self.form == Form::Rect { self.r } else { around_of(rings.iter().flatten().copied(), self.r) };
        let w = Self::pattern_width(width);
        let (wide, high) = (r.width(), r.height());
        if pattern == Pattern::Solid {
            return Some(Inside::Area(rings.into_iter().map(|v| self.turned(v)).collect()));
        }
        let lines = |lines: Vec<Vec<PtF>>| Some(Inside::Lines { lines: lines.into_iter().map(|l| self.turned(l)).collect(), width: w });
        let base = width * 2.0 + 5.0;
        // (so many lines cross it at a gap of one pixel)
        let across = wide + high;
        let gap = base.max(across / MAX_LINES);
        // (the hachure rises to the right)
        let angle = -41.0f32.to_radians();
        match pattern {
            Pattern::Solid => None,
            Pattern::Hachure => lines(hatch(&rings, r, angle, gap).into_iter().flatten().map(|(a, b)| vec![a, b]).collect()),
            Pattern::CrossHatch => {
                let gap = base.max(2.0 * across / MAX_LINES);
                let set = |angle| hatch(&rings, r, angle, gap).into_iter().flatten().map(|(a, b)| vec![a, b]);
                lines(set(angle).chain(set(angle + FRAC_PI_2)).collect())
            }
            Pattern::Zigzag => {
                // (neighbouring lines joined at alternate ends: one stroke that turns back and forth)
                let mut path = Vec::new();
                for (i, pieces) in hatch(&rings, r, angle, gap).into_iter().enumerate() {
                    if i % 2 == 0 {
                        path.extend(pieces.into_iter().flat_map(|(a, b)| [a, b]));
                    } else {
                        path.extend(pieces.into_iter().rev().flat_map(|(a, b)| [b, a]));
                    }
                }
                // (a stroke that would lead across a notch or a hole is cut there)
                lines(cut_path(&rings, &path))
            }
            Pattern::Dashed => {
                let (on, off) = (width * 2.0 + 5.0, width + 4.0);
                // (dashes as well as lines are counted)
                let gap = base.max((wide * high / (on + off) / MAX_DOTS).max(across / MAX_LINES));
                let mut out = Vec::new();
                for (a, b) in hatch(&rings, r, angle, gap).into_iter().flatten() {
                    out.extend(super::model::dashed_segments(a, b, on, off).into_iter().map(|(a, b)| vec![a, b]));
                }
                lines(out)
            }
            Pattern::ZigzagLine => {
                // (every swing is a point: a large rectangle gets larger swings)
                let gap = gap.max((wide * high / (0.6 * MAX_POINTS)).sqrt());
                let (amp, step) = (gap * 0.28, gap * 0.6);
                let out = hatch(&rings, r, angle, gap).into_iter().flatten().filter_map(|(a, b)| {
                    let long = dist(a, b);
                    let n = (long / step).round() as usize;
                    if n < 1 {
                        return None;
                    }
                    let u = ((b.0 - a.0) / long, (b.1 - a.1) / long);
                    let points = (0..=n).map(|i| {
                        // (the ends stay on the outline; between them it swings to either side)
                        let side = if i == 0 || i == n { 0.0 } else if i % 2 == 0 { -amp } else { amp };
                        let d = long * i as f32 / n as f32;
                        (a.0 + u.0 * d - u.1 * side, a.1 + u.1 * d + u.0 * side)
                    });
                    // (a rectangle's swings are pushed back in, any other outline's are cut off)
                    Some(if self.form == Form::Rect {
                        vec![points.map(|p| clamp_into(&rings, self.r, self.radius(), p)).collect()]
                    } else {
                        cut_path(&rings, &points.collect::<Vec<_>>())
                    })
                });
                lines(out.flatten().collect())
            }
            Pattern::Dots => {
                let radius = (w * 0.75).max(1.5);
                let gap = base.max((wide * high / MAX_DOTS).sqrt());
                let (nx, ny) = ((wide / gap) as usize, (high / gap) as usize);
                // (the grid stands in the middle)
                let (x0, y0) = (r.l + (wide - nx.saturating_sub(1) as f32 * gap) / 2.0, r.t + (high - ny.saturating_sub(1) as f32 * gap) / 2.0);
                let at = (0..ny).flat_map(|j| (0..nx).map(move |i| (x0 + i as f32 * gap, y0 + j as f32 * gap)));
                let at: Vec<PtF> = at
                    .filter(|p| if self.form == Form::Rect { disc_inside(self.r, self.radius(), *p, radius) } else { winding(&rings, *p) != 0 && edge_distance(&rings, *p) >= radius })
                    .collect();
                Some(Inside::Dots { at: self.turned(at), r: radius })
            }
            Pattern::Sunburst => {
                let c = self.middle();
                let reach = [(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)].into_iter().map(|p| dist(c, p)).fold(0.0, f32::max) + 1.0;
                // (rays a gap apart where they leave a circle around the corners)
                let n = ((TAU * reach / (base * 1.4)).round()).clamp(8.0, MAX_LINES);
                let out = (0..n as usize).flat_map(|i| {
                    let a = i as f32 / n * TAU;
                    cut(&rings, c, (c.0 + reach * a.cos(), c.1 + reach * a.sin())).into_iter().map(|(a, b)| vec![a, b])
                });
                lines(out.collect())
            }
        }
    }

    /// Whether `p` (picture) is where it is filled.
    pub fn contains(&self, p: PtF) -> bool {
        let p = self.to_local(p);
        if self.form == Form::Rect { disc_inside(self.r, self.radius(), p, 0.0) } else { winding(&self.geometry().rings, p) != 0 }
    }

    /// Whether `p` (picture) is in its body, where a double click types: without a call-out's tail, and a frame's hole included.
    pub fn in_body(&self, p: PtF) -> bool {
        if self.form == Form::Rect {
            return self.contains(p);
        }
        let (p, g) = (self.to_local(p), self.geometry());
        match g.body {
            Some(body) => winding(std::slice::from_ref(&body), p) != 0,
            None => g.rings.iter().any(|r| winding(std::slice::from_ref(r), p) != 0),
        }
    }

    /// Whether `p` (picture) is on a drawn line, within `reach` of its middle.
    pub fn on_border(&self, p: PtF, reach: f32) -> bool {
        let p = self.to_local(p);
        if self.form != Form::Rect {
            let g = self.geometry();
            let ring = g.border && edge_distance(&g.rings, p) <= reach;
            return ring || g.lines.iter().flat_map(|l| l.windows(2)).any(|w| dist_to_segment(p, w[0], w[1]) <= reach);
        }
        let (r, rad) = (self.r, self.radius());
        // the distance to a rounded rectangle's outline: to the inner rectangle of the corners' middles, less the radius
        let c = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
        let q = ((p.0 - c.0).abs() - (r.width() / 2.0 - rad), (p.1 - c.1).abs() - (r.height() / 2.0 - rad));
        let d = if rad > 0.0 {
            q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - rad
        } else {
            // (sharp corners are picked in their square, as they always were)
            q.0.max(q.1)
        };
        d.abs() <= reach
    }

    /// The box around the turned box and all that is drawn, a call-out's tip included.
    pub fn around(&self) -> FRect {
        if self.form == Form::Rect {
            if self.angle == 0.0 {
                return self.r;
            }
            let v = self.outline();
            return around_of(v.iter().copied(), FRect::from_pts(v[0], v[0]));
        }
        let r = self.r;
        let g = self.geometry();
        let box_ = [(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)];
        let all = box_.into_iter().chain(g.rings.into_iter().chain(g.lines).flatten()).map(|p| self.to_picture(p));
        let first = self.to_picture((r.l, r.t));
        around_of(all, FRect::from_pts(first, first))
    }
}

fn closed(mut v: Vec<PtF>) -> Vec<PtF> {
    v.extend(v.first().copied());
    v
}

/// `start` widened to take in the points.
fn around_of(points: impl Iterator<Item = PtF>, start: FRect) -> FRect {
    points.fold(start, |a, p| a.union(&FRect::from_pts(p, p)))
}

fn dist(a: PtF, b: PtF) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

pub fn turn(p: PtF, around: PtF, angle: f32) -> PtF {
    if angle == 0.0 {
        return p;
    }
    let (sin, cos) = angle.sin_cos();
    let (x, y) = (p.0 - around.0, p.1 - around.1);
    (around.0 + x * cos - y * sin, around.1 + x * sin + y * cos)
}

/// The part of a polyline between the distances `from` and `to` along it.
fn along(line: &[PtF], from: f32, to: f32) -> Vec<PtF> {
    let mut out = Vec::new();
    let mut at = 0.0;
    let mix = |a: PtF, b: PtF, t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    for w in line.windows(2) {
        let len = dist(w[0], w[1]);
        let end = at + len;
        if len > 0.0 && end > from && at < to {
            if out.is_empty() {
                out.push(mix(w[0], w[1], ((from - at) / len).max(0.0)));
            }
            out.push(mix(w[0], w[1], ((to - at) / len).min(1.0)));
        }
        at = end;
    }
    out
}

fn edges(rings: &[Vec<PtF>]) -> impl Iterator<Item = (PtF, PtF)> + '_ {
    rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
}

/// How often the outlines go round `p`: none where they are not filled.
pub fn winding(rings: &[Vec<PtF>], p: PtF) -> i32 {
    edges(rings).fold(0, |n, (a, b)| {
        let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
        if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
            n + 1
        } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
            n - 1
        } else {
            n
        }
    })
}

/// How far `p` is from the nearest edge of the outlines.
pub fn edge_distance(rings: &[Vec<PtF>], p: PtF) -> f32 {
    edges(rings).map(|(a, b)| dist_to_segment(p, a, b)).fold(f32::MAX, f32::min)
}

/// The parts of the segment `a`-`b` that lie where the outlines are filled, their edges included, from `a` on.
fn cut(rings: &[Vec<PtF>], a: PtF, b: PtF) -> Vec<(PtF, PtF)> {
    let d = (b.0 - a.0, b.1 - a.1);
    let mut at = vec![0.0f32, 1.0];
    for (p, q) in edges(rings) {
        let e = (q.0 - p.0, q.1 - p.1);
        let cross = d.0 * e.1 - d.1 * e.0;
        if cross.abs() < 1e-6 {
            continue;
        }
        let to = (p.0 - a.0, p.1 - a.1);
        let (t, u) = ((to.0 * e.1 - to.1 * e.0) / cross, (to.0 * d.1 - to.1 * d.0) / cross);
        if t > 0.0 && t < 1.0 && (-1e-4..=1.0 + 1e-4).contains(&u) {
            at.push(t);
        }
    }
    at.sort_by(f32::total_cmp);
    let on = |t: f32| (a.0 + d.0 * t, a.1 + d.1 * t);
    let mut out: Vec<(f32, f32)> = Vec::new();
    for w in at.windows(2) {
        let (from, to) = (w[0], w[1]);
        if to - from <= 1e-4 {
            continue;
        }
        let middle = on((from + to) / 2.0);
        if winding(rings, middle) != 0 || edge_distance(rings, middle) < 0.05 {
            match out.last_mut() {
                Some(last) if from - last.1 <= 1e-4 => last.1 = to,
                _ => out.push((from, to)),
            }
        }
    }
    out.into_iter().map(|(from, to)| (on(from), on(to))).collect()
}

/// A polyline cut to the outlines: the pieces of it that stay, each as long as it is unbroken.
fn cut_path(rings: &[Vec<PtF>], path: &[PtF]) -> Vec<Vec<PtF>> {
    let mut out: Vec<Vec<PtF>> = Vec::new();
    for w in path.windows(2) {
        for (a, b) in cut(rings, w[0], w[1]) {
            match out.last_mut() {
                Some(last) if last.last().is_some_and(|p| dist(*p, a) < 0.01) => last.push(b),
                _ => out.push(vec![a, b]),
            }
        }
    }
    out
}

/// Parallel lines at `angle`, `gap` apart, cut to the outlines that lie in `r`, one after the other across it: for each line that
/// has any, its pieces.
fn hatch(rings: &[Vec<PtF>], r: FRect, angle: f32, gap: f32) -> Vec<Vec<(PtF, PtF)>> {
    let c = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
    let reach = r.width().hypot(r.height()) / 2.0 + 1.0;
    let (sin, cos) = angle.sin_cos();
    // (a line in the middle, and as many to either side as reach the corners)
    let n = (reach / gap).ceil() as i32;
    (-n..=n)
        .map(|i| {
            let o = i as f32 * gap;
            let m = (c.0 - sin * o, c.1 + cos * o);
            cut(rings, (m.0 - cos * reach, m.1 - sin * reach), (m.0 + cos * reach, m.1 + sin * reach))
        })
        .filter(|pieces| !pieces.is_empty())
        .collect()
}

/// Whether the disc of radius `d` around `p` is inside the upright rounded rectangle.
fn disc_inside(r: FRect, radius: f32, p: PtF, d: f32) -> bool {
    if p.0 - d < r.l || p.0 + d > r.r || p.1 - d < r.t || p.1 + d > r.b {
        return false;
    }
    let c = (p.0.clamp(r.l + radius, (r.r - radius).max(r.l + radius)), p.1.clamp(r.t + radius, (r.b - radius).max(r.t + radius)));
    (p.0 - c.0).hypot(p.1 - c.1) + d <= radius.max(d)
}

/// `p` moved back inside the rounded rectangle when it swung out of it.
fn clamp_into(rings: &[Vec<PtF>], r: FRect, radius: f32, p: PtF) -> PtF {
    if disc_inside(r, radius, p, 0.0) {
        return p;
    }
    let c = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
    cut(rings, c, p).first().map_or(c, |(_, at)| *at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(r: FRect, radius: f32, dash: Dash, pattern: Option<Pattern>) -> Boxed {
        Boxed { look: BoxLook { dash, radius, pattern, ..BoxLook::default() }, ..Boxed::new(r) }
    }

    fn rect(w: f32, h: f32) -> FRect {
        FRect { l: 10.0, t: 20.0, r: 10.0 + w, b: 20.0 + h }
    }

    fn points(i: &Inside) -> Vec<PtF> {
        match i {
            Inside::Area(v) => v.concat(),
            Inside::Lines { lines, .. } => lines.concat(),
            Inside::Dots { at, .. } => at.clone(),
        }
    }

    #[test]
    fn a_radius_is_never_more_than_half_the_shorter_side_and_comes_back() {
        let mut b = boxed(rect(200.0, 100.0), 24.0, Dash::Solid, None);
        assert_eq!(b.radius(), 24.0);
        b.r = rect(200.0, 20.0);
        assert_eq!(b.radius(), 10.0);
        b.r = rect(200.0, 100.0);
        assert_eq!(b.radius(), 24.0);
        // sharp: the four corners; rounded: nothing outside the rectangle, and no corner point
        assert_eq!(boxed(rect(20.0, 10.0), 0.0, Dash::Solid, None).outline().len(), 4);
        let round = b.outline();
        assert!(round.iter().all(|p| b.r.inflate(0.01).contains(*p)) && round.iter().all(|p| *p != (b.r.l, b.r.t)));
    }

    #[test]
    fn dashes_run_on_around_the_corners_and_the_last_ends_before_the_first() {
        let b = boxed(rect(200.0, 100.0), 24.0, Dash::Dashed, None);
        let Pieces::Dashes(v) = b.border(4.0) else { panic!() };
        // one of them goes around the top-right corner: it has points both on the top and beyond it
        assert!(v.iter().any(|d| d.iter().any(|p| (p.1 - b.r.t).abs() < 0.01) && d.iter().any(|p| p.1 > b.r.t + 3.0 && p.0 > b.r.r - 24.0)));
        let (first, last) = (v[0][0], *v.last().unwrap().last().unwrap());
        assert!(dist(first, last) > 4.0, "a gap before the start");
        let Pieces::Dots(d) = boxed(rect(200.0, 100.0), 0.0, Dash::Dotted, None).border(4.0) else { panic!() };
        assert!(d.len() > 10 && dist(d[0], *d.last().unwrap()) > 4.0, "no dot twice");
    }

    #[test]
    fn no_pattern_reaches_outside_a_rounded_outline() {
        for pattern in Pattern::ALL {
            for (w, h, radius) in [(200.0, 100.0, 24.0), (80.0, 80.0, 40.0), (300.0, 30.0, 24.0), (9.0, 7.0, 24.0)] {
                let b = boxed(rect(w, h), radius, Dash::Solid, Some(pattern));
                let i = b.inside(4.0).unwrap();
                // (within the tenth of a pixel by which the sampled corners cut the true circle)
                let grown = boxed(b.r.inflate(0.1), b.radius() + 0.1, Dash::Solid, None);
                assert!(points(&i).iter().all(|p| grown.contains(*p)), "{pattern:?} {w}x{h}");
                if let Inside::Dots { at, r } = &i {
                    assert!(at.iter().all(|p| disc_inside(b.r.inflate(0.1), b.radius() + 0.1, *p, *r)), "{w}x{h}: a whole dot");
                }
                assert!(w < 20.0 || !points(&i).is_empty(), "{pattern:?} {w}x{h} shows something");
            }
        }
    }

    #[test]
    fn a_very_large_rectangle_gets_a_wider_pattern_instead_of_thousands_of_lines() {
        for pattern in Pattern::ALL {
            let b = boxed(rect(3840.0, 2160.0), 0.0, Dash::Solid, Some(pattern));
            match b.inside(2.5).unwrap() {
                Inside::Area(_) => {}
                Inside::Lines { lines, .. } => {
                    let most = if pattern == Pattern::Dashed { MAX_DOTS * 1.2 } else { MAX_LINES * 1.05 };
                    assert!(lines.len() as f32 <= most, "{pattern:?}: {}", lines.len());
                }
                Inside::Dots { at, .. } => assert!(at.len() as f32 <= MAX_DOTS * 1.05, "{}", at.len()),
            }
        }
    }

    #[test]
    fn a_turned_rectangle_turns_around_its_middle() {
        let mut b = boxed(rect(100.0, 40.0), 0.0, Dash::Solid, None);
        let m = b.middle();
        for deg in [30.0f32, 90.0] {
            b.angle = deg.to_radians();
            let p = (m.0 + 50.0, m.1);
            let q = b.to_picture(p);
            assert!(dist(q, (m.0 + 50.0 * b.angle.cos(), m.1 + 50.0 * b.angle.sin())) < 0.01);
            assert!(dist(b.to_local(q), p) < 0.01);
            assert!(b.on_border(q, 1.0) && !b.on_border(m, 1.0) && b.contains(m));
        }
        // a quarter turn: as high as it was wide
        let a = b.around();
        assert!((a.width() - 40.0).abs() < 0.01 && (a.height() - 100.0).abs() < 0.01);
    }

    #[test]
    fn a_rounded_corner_is_picked_on_its_curve() {
        let b = boxed(rect(200.0, 100.0), 24.0, Dash::Solid, None);
        let on = (b.r.l + 24.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2), b.r.t + 24.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2));
        assert!(b.on_border(on, 2.0) && !b.on_border((b.r.l, b.r.t), 2.0) && !b.contains((b.r.l + 1.0, b.r.t + 1.0)));
    }
}
