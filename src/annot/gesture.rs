//! What the pointer does to the document, pure: a press, a move and a release turn into a new item, a moved or resized one, a moved or
//! resized snip rectangle, a crop or a picked colour, according to the tool. The overlay only feeds in positions (device pixels of the
//! virtual screen, as `f32`) and whether Shift is down; every decision is here, where it is tested without a window.
//!
//! History: a drag that changes something is ONE step, taken at the first real movement (a click on an item that moves nothing is not a
//! step), and an item that is drawn is one step when the button comes up.

use std::sync::Arc;

use super::boxed::Boxed;
use super::line::Place;
use super::model::{Bitmap, Color, Doc, FRect, Grip, Handle, Item, Kind, PtF, Tool, constrain_line, constrain_square, drag_box, resize_rect};
use crate::rect::Rect;

#[derive(Clone, Debug)]
enum Drag {
    Idle,
    /// A new item is being shaped from `start`.
    Draw { start: PtF },
    /// The crop tool's rectangle.
    Crop { start: PtF },
    /// The area tool's rectangle.
    Area { start: PtF },
    /// A press inside the area: the first real movement lifts it (the pixels are the overlay's, see [`Gesture::wants_lift`]).
    Lift { from: PtF },
    MoveItem { id: u32, from: PtF, orig: Item, pushed: bool, was_selected: bool },
    GripItem { id: u32, grip: Grip, from: PtF, orig: Item, pushed: bool },
    /// In crop mode: the picture is slid under the piece's frame.
    Slide { id: u32, from: PtF, orig: Item, pushed: bool },
    /// A line's text, slid along the line. `at`: where it stood, `press`: the place of the line nearest the press, so that it does
    /// not jump to the pointer.
    Label { id: u32, from: PtF, orig: Item, at: f32, press: f32, pushed: bool },
    /// A text's width grip.
    Width { id: u32, from: PtF, pushed: bool },
    /// Selecting in the text being typed.
    Select { from: PtF },
    ResizeSel { h: Handle, orig: Rect, pushed: bool },
    MoveSel { from: PtF, orig: Rect, pushed: bool },
    /// The picker waits for the release.
    Pick,
    /// The fill tool: a click or a box, known when the pointer has moved or not.
    Fill { start: PtF },
}

/// What a release came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Done {
    Nothing,
    /// The document changed.
    Changed,
    /// The colour at this point is wanted (the pixels are the overlay's).
    Pick(PtF),
    /// A background is to be filled (the pixels are the overlay's), starting at `from`. `within`: the dragged box, in whole
    /// pixels; `None`: it was a click.
    Fill { from: PtF, within: Option<FRect> },
}

#[derive(Clone, Debug)]
pub struct Gesture {
    drag: Drag,
}

impl Default for Gesture {
    fn default() -> Gesture {
        Gesture { drag: Drag::Idle }
    }
}

/// A drag of less than this many pixels (times the unit) is a click.
const CLICK_PX: f32 = 3.0;
/// How near the middle of a line a dragged text is caught (logical px).
const CATCH_PX: f32 = 8.0;

fn clamp_into(p: PtF, r: &Rect) -> PtF {
    (p.0.clamp(r.left as f32, r.right as f32), p.1.clamp(r.top as f32, r.bottom as f32))
}

fn dist(a: PtF, b: PtF) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

impl Gesture {
    /// Whether a button is down on something (the session is then not timed out, and nothing else should happen to the document).
    pub fn active(&self) -> bool {
        !matches!(self.drag, Drag::Idle)
    }

    /// A single click's press (the overlay counts clicks).
    #[cfg(test)]
    pub fn press(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        self.press_counted(d, p, shift, 1);
    }

    /// `clicks`: 2 for the second press of a double click.
    pub fn press_counted(&mut self, d: &mut Doc, p: PtF, shift: bool, clicks: usize) {
        d.end_nudge();
        // a text's width grip comes before everything, the snip's handles too (a text often ends at the snip's edge)
        if let Some(id) = d.width_grip_at(p) {
            self.drag = Drag::Width { id, from: p, pushed: false };
            return;
        }
        if d.editing().is_some() {
            if d.in_open_text(p)
                && let Some(pos) = d.text_position(p)
            {
                d.move_caret(|e| if clicks >= 2 { e.select_word(pos) } else { e.set_caret(pos, shift) });
                self.drag = Drag::Select { from: p };
                return;
            }
            d.finish_edit();
        }
        // the handles of the snip's rectangle come first, whatever the tool
        // (no handles while zoomed in: they are not on the screen then)
        if let Some(h) = d.sel_handle_at(p).filter(|_| d.zoom <= 1.0) {
            // (an area would no longer fit a resized snip)
            d.area = None;
            self.drag = Drag::ResizeSel { h, orig: d.sel, pushed: false };
            return;
        }
        let inside = d.sel_f().inflate(d.tolerance()).contains(p);
        let p = clamp_into(p, &d.sel);
        // the handles of the selected item; a line just drawn has them while its tool is still on
        let is_line = |i: &Item| matches!(i.kind, Kind::Arrow(_) | Kind::Line(_));
        let near = d.tolerance() / 3.0;
        let on_label = |i: &Item| matches!(&i.kind, Kind::Arrow(s) | Kind::Line(s) if s.text_at(p, i.width, near));
        let drawing_lines = matches!(d.tool, Tool::Arrow | Tool::Line);
        let drawing_boxes = matches!(d.tool, Tool::Rect | Tool::Ellipse | Tool::Shape);
        // (a piece just lifted is selected while the area tool is still on)
        let held = |i: &&Item| {
            d.tool == Tool::Select || (drawing_lines && is_line(i)) || (drawing_boxes && matches!(i.kind, Kind::Boxed(_))) || (d.tool == Tool::Area && matches!(i.kind, Kind::Piece { .. }))
        };
        if let Some(it) = d.selected.and_then(|id| d.item(id)).filter(held).cloned() {
            let reach = 7.0 * d.reach_unit();
            // (a handle in the middle of a part gives way to a double click, which types, and to the line's text)
            let gives_way = |g: Grip| is_line(&it) && matches!(g, Grip::NewBend(_) | Grip::Middle) && (clicks >= 2 || on_label(&it));
            // (a piece so small that its corners reach its middle is still moved by its middle)
            let middle = matches!(it.kind, Kind::Piece { .. }).then(|| it.picture_rect()).map(|r| ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0));
            let moves = |q: PtF| middle.is_some_and(|m| dist(m, p) < dist(q, p));
            // (crop marks are taken where they are drawn: the one nearest the press, an earlier one before a later)
            let cropping = d.cropping() == Some(it.id);
            let unit = d.reach_unit();
            let off_mark = |g: Grip, q: PtF| {
                let Grip::Edge(h) = g else { return f32::INFINITY };
                let from = ((p.0 - q.0) / unit, (p.1 - q.1) / unit);
                let off = |r: FRect| dist(from, (from.0.clamp(r.l, r.r), from.1.clamp(r.t, r.b)));
                crate::annot::model::crop_mark(h).into_iter().map(off).fold(f32::INFINITY, f32::min)
            };
            let taken = if cropping {
                let near = d.grips_of(&it).into_iter().map(|(g, q)| (off_mark(g, q), g, q)).filter(|(off, ..)| *off <= crate::annot::model::CROP_REACH);
                near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, g, q)| (g, q))
            } else {
                d.grips_of(&it).into_iter().find(|(g, q)| dist(*q, p) <= reach && !gives_way(*g) && !moves(*q))
            };
            if let Some((grip, _)) = taken {
                if clicks >= 2 && d.remove_bend(it.id, grip) {
                    self.drag = Drag::Idle;
                } else {
                    self.drag = Drag::GripItem { id: it.id, grip, from: p, orig: it, pushed: false };
                }
                return;
            }
        }
        // in crop mode a press on no handle slides the picture; outside the frame it only leaves the mode
        if let Some(id) = d.cropping()
            && let Some(orig) = d.item(id).cloned()
        {
            let frame = orig.picture_rect();
            if frame.contains(p) {
                self.drag = Drag::Slide { id, from: p, orig, pushed: false };
            } else {
                // (a press that just missed a handle does not leave the mode)
                if !frame.inflate(crate::annot::model::CROP_REACH * d.reach_unit()).contains(p) {
                    d.crop = None;
                }
                self.drag = Drag::Idle;
            }
            return;
        }
        // (a mode left behind does not come back when its piece is clicked again)
        d.crop = None;
        // a double click types into a line or a rectangle (after the selected item's grips; a text or marker inside keeps its own)
        if clicks >= 2
            && (d.tool == Tool::Select || drawing_boxes || drawing_lines)
            && let Some(id) = d.type_target(p)
        {
            d.edit_text(id);
            self.drag = Drag::Idle;
            return;
        }
        // a line's text is dragged along its line: the selected line's under its own tools, any line's under Select
        let chosen = d.selected.and_then(|id| d.item(id)).filter(|i| (d.tool == Tool::Select || drawing_lines) && on_label(i));
        let hit = || d.top_hit(p).and_then(|id| d.item(id)).filter(|i| d.tool == Tool::Select && on_label(i));
        if let Some(orig) = chosen.or_else(hit).cloned()
            && let Kind::Arrow(s) | Kind::Line(s) = &orig.kind
        {
            let (at, press) = (s.place_label(orig.width).along, s.nearest_along(p));
            d.selected = Some(orig.id);
            self.drag = Drag::Label { id: orig.id, from: p, orig, at, press, pushed: false };
            return;
        }
        if drawing_lines || drawing_boxes {
            d.selected = None;
        }
        match d.tool {
            Tool::Select => {
                if let Some(id) = d.top_hit(p) {
                    let was_selected = d.selected == Some(id);
                    d.selected = Some(id);
                    let orig = d.item(id).cloned().expect("hit item exists");
                    self.drag = Drag::MoveItem { id, from: p, orig, pushed: false, was_selected };
                } else {
                    d.selected = None;
                    self.drag = if inside && d.zoom <= 1.0 { Drag::MoveSel { from: p, orig: d.sel, pushed: false } } else { Drag::Idle };
                }
            }
            _ if !inside => self.drag = Drag::Idle,
            Tool::Area => {
                if d.area.is_some_and(|r| r.contains(p)) {
                    self.drag = Drag::Lift { from: p };
                    return;
                }
                // the piece that was just moved can be moved again; anywhere else starts a new area
                let again = d.selected.filter(|id| d.top_hit(p) == Some(*id)).and_then(|id| d.item(id)).filter(|i| matches!(i.kind, Kind::Piece { .. })).cloned();
                d.area = None;
                match again {
                    Some(orig) => self.drag = Drag::MoveItem { id: orig.id, from: p, orig, pushed: false, was_selected: false },
                    None => {
                        d.selected = None;
                        self.drag = Drag::Area { start: p };
                    }
                }
            }
            Tool::Text => {
                let hit = d.top_hit(p).filter(|id| matches!(d.item(*id).map(|i| &i.kind), Some(Kind::Text { .. })));
                match hit {
                    Some(id) => d.edit_text(id),
                    None => {
                        d.begin_text(p);
                    }
                }
                self.drag = Drag::Idle;
            }
            Tool::Number => {
                let n = d.next_number();
                d.draft = Some(d.new_item(Kind::number(p, n, None)));
                self.drag = Drag::Draw { start: p };
            }
            Tool::Lens => {
                // a glass that is there is slid; anywhere else a new one is put down
                match d.top_hit(p).and_then(|id| d.item(id)).filter(|i| matches!(i.kind, Kind::Lens { .. })).cloned() {
                    Some(orig) => {
                        d.selected = Some(orig.id);
                        self.drag = Drag::MoveItem { id: orig.id, from: p, orig, pushed: false, was_selected: false };
                    }
                    None => {
                        d.selected = None;
                        d.draft = Some(d.new_item(Kind::Lens { at: p }));
                        self.drag = Drag::Draw { start: p };
                    }
                }
            }
            Tool::Picker => self.drag = Drag::Pick,
            Tool::Fill => self.drag = Drag::Fill { start: p },
            Tool::Crop => {
                d.crop_draft = Some(FRect::from_pts(p, p));
                self.drag = Drag::Crop { start: p };
            }
            Tool::Arrow | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Shape | Tool::Pencil | Tool::Marker | Tool::Censor | Tool::Eraser | Tool::Spotlight => {
                let kind = match d.tool {
                    Tool::Arrow => Kind::arrow(p, p),
                    Tool::Line => Kind::line(p, p),
                    Tool::Rect => Kind::rect(FRect::from_pts(p, p)),
                    Tool::Ellipse => Kind::ellipse(FRect::from_pts(p, p)),
                    Tool::Shape => Kind::shape(FRect::from_pts(p, p), d.shape, d.unit),
                    Tool::Pencil => Kind::Pencil(vec![p]),
                    Tool::Marker => Kind::Marker(vec![p]),
                    Tool::Eraser => Kind::Erase(vec![p]),
                    Tool::Censor => Kind::Censor { r: FRect::from_pts(p, p), mode: d.censor },
                    _ => Kind::Spotlight(FRect::from_pts(p, p)),
                };
                d.draft = Some(d.new_item(kind));
                self.drag = Drag::Draw { start: p };
            }
        }
    }

    /// The area a movement to `p` is about to lift: the overlay takes its pixels and calls [`Gesture::lift`] before [`Gesture::moved`].
    pub fn wants_lift(&self, d: &Doc, p: PtF) -> Option<FRect> {
        match self.drag {
            Drag::Lift { from } if dist(p, from) >= CLICK_PX * d.reach_unit() => d.area,
            _ => None,
        }
    }

    /// The area became a piece: the drag goes on with it.
    pub fn lift(&mut self, d: &mut Doc, bitmap: Arc<Bitmap>, fill: Color) {
        let (Drag::Lift { from }, Some(r)) = (&self.drag, d.area) else { return };
        let from = *from;
        let id = d.lift(bitmap, r, fill);
        let orig = d.item(id).cloned().expect("the lifted piece exists");
        self.drag = Drag::MoveItem { id, from, orig, pushed: true, was_selected: false };
    }

    pub fn moved(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        let unit = d.reach_unit();
        match self.drag.clone() {
            Drag::Idle | Drag::Pick | Drag::Lift { .. } => {}
            Drag::Label { id, from, orig, at, press, pushed } => {
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::Label { id, from, orig: orig.clone(), at, press, pushed: true };
                }
                let (Kind::Arrow(s) | Kind::Line(s)) = &orig.kind else { return };
                let long = s.place_label(orig.width).length;
                let now = (at + s.nearest_along(p) - press).clamp(0.0, long);
                // (the middle catches it)
                let place = if (now - long / 2.0).abs() <= CATCH_PX * unit { Place::Centre } else { Place::At(now / long.max(1.0)) };
                d.move_label(id, place);
            }
            Drag::Width { id, from, pushed } => {
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.step_for(id);
                    self.drag = Drag::Width { id, from, pushed: true };
                }
                d.drag_width(id, p);
            }
            Drag::Select { from } => {
                // (a press that does not move keeps the word a double click took)
                if dist(p, from) >= CLICK_PX * unit
                    && let Some(pos) = d.text_position(p)
                {
                    d.move_caret(|e| e.set_caret(pos, true));
                }
            }
            Drag::Area { start } => {
                let p = clamp_into(p, &d.sel);
                let end = if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p };
                let r = FRect::from_pts((start.0.round(), start.1.round()), (end.0.round(), end.1.round()));
                d.area = (r.width() >= CLICK_PX * unit && r.height() >= CLICK_PX * unit).then_some(r);
            }
            Drag::Draw { start } => {
                let p = clamp_into(p, &d.sel);
                let Some(draft) = d.draft.as_mut() else { return };
                let boxed = |p: PtF| FRect::from_pts(start, if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p });
                match &mut draft.kind {
                    Kind::Arrow(s) | Kind::Line(s) => s.b = if shift { constrain_line(start, p) } else { p },
                    Kind::Boxed(b) => {
                        b.r = boxed(p);
                        if b.form.is_callout() {
                            point_somewhere(b, d.sel);
                        }
                    }
                    Kind::Spotlight(r) => *r = boxed(p),
                    Kind::Censor { r, .. } => *r = boxed(p),
                    Kind::Pencil(v) | Kind::Marker(v) | Kind::Erase(v) => {
                        if shift {
                            *v = vec![start, constrain_line(start, p)];
                        } else if v.last().is_none_or(|l| dist(*l, p) >= unit) {
                            v.push(p);
                        }
                    }
                    Kind::Lens { at } => *at = p,
                    Kind::Number { at, arrow, .. } => {
                        let target = if shift { constrain_line(start, p) } else { p };
                        *arrow = if dist(*at, target) >= draft.width + CLICK_PX * unit { Some(target) } else { None };
                    }
                    _ => {}
                }
            }
            Drag::Crop { start } => {
                let p = clamp_into(p, &d.sel);
                d.crop_draft = Some(FRect::from_pts(start, if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p }));
            }
            Drag::Fill { start } => {
                let p = clamp_into(p, &d.sel);
                d.fill_draft = (dist(start, p) >= CLICK_PX * unit).then(|| {
                    let end = if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p };
                    FRect::from_pts((start.0.round(), start.1.round()), (end.0.round(), end.1.round()))
                });
            }
            Drag::MoveItem { id, from, orig, pushed, .. } => {
                let delta = (p.0 - from.0, p.1 - from.1);
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::MoveItem { id, from, orig: orig.clone(), pushed: true, was_selected: false };
                }
                let delta = d.keep_inside(&orig, delta);
                d.replace_item(id, orig.moved(delta));
            }
            Drag::Slide { id, from, orig, pushed } => {
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                let now = d.slid_piece(&orig, from, p);
                if !pushed {
                    // (a picture shown whole has nowhere to go: no step for nothing)
                    if now == orig {
                        return;
                    }
                    d.push_undo();
                    self.drag = Drag::Slide { id, from, orig, pushed: true };
                }
                d.replace_item(id, now);
            }
            Drag::GripItem { id, grip, from, orig, pushed } => {
                // (an angle is read from where the pointer is: pushed back into the snip it would bend)
                let p = if grip == Grip::Rotate { p } else { clamp_into(p, &d.sel) };
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                // (a side that is shown whole cannot be pulled further out: no step for nothing)
                if !pushed
                    && d.cropping() == Some(id)
                    && let Grip::Edge(h) = grip
                    && d.cropped_piece(&orig, h, from, p) == orig
                {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::GripItem { id, grip, from, orig: orig.clone(), pushed: true };
                }
                let mut now = match (&orig.kind, grip) {
                    (Kind::Piece { .. }, Grip::Edge(h)) if d.cropping() == Some(orig.id) => d.cropped_piece(&orig, h, from, p),
                    (Kind::Piece { .. }, Grip::Edge(h)) => d.resized_piece(&orig, h, from, p),
                    _ => drag_box(&orig, grip, from, p, shift).unwrap_or_else(|| orig.with_grip(grip, p, shift)),
                };
                if grip == Grip::Tip
                    && let Kind::Boxed(b) = &mut now.kind
                    && let Some(tip) = b.tip_at()
                {
                    *b = b.with_tip(clamp_into(tip, &d.sel));
                }
                // (a rectangle's text wraps to its width)
                if matches!(now.kind, Kind::Boxed(_)) {
                    now.relayout(false);
                }
                d.replace_item(id, now);
            }
            Drag::ResizeSel { h, orig, pushed } => {
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::ResizeSel { h, orig, pushed: true };
                }
                let r = resize_rect(FRect::of(orig), h, p, shift);
                d.set_sel(r);
            }
            Drag::MoveSel { from, orig, pushed } => {
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::MoveSel { from, orig, pushed: true };
                }
                let (dx, dy) = ((p.0 - from.0).round() as i32, (p.1 - from.1).round() as i32);
                // the rectangle keeps its size and stays on the screen
                let dx = dx.clamp(d.limit.left - orig.left, d.limit.right - orig.right);
                let dy = dy.clamp(d.limit.top - orig.top, d.limit.bottom - orig.bottom);
                d.sel = Rect::new(orig.left + dx, orig.top + dy, orig.right + dx, orig.bottom + dy);
            }
        }
    }

    pub fn released(&mut self, d: &mut Doc, p: PtF, shift: bool) -> Done {
        self.moved(d, p, shift);
        let unit = d.reach_unit();
        let drag = std::mem::replace(&mut self.drag, Drag::Idle);
        match drag {
            Drag::Idle => Done::Nothing,
            Drag::Pick => Done::Pick(p),
            Drag::Fill { start } => Done::Fill { from: start, within: d.fill_draft.take() },
            Drag::Area { .. } | Drag::Lift { .. } => Done::Nothing,
            Drag::Draw { .. } => {
                let Some(item) = d.draft.take() else { return Done::Nothing };
                if big_enough(&item, unit) {
                    let stays = matches!(item.kind, Kind::Arrow(_) | Kind::Line(_) | Kind::Boxed(_));
                    let id = d.add(item);
                    // (ready to be bent or turned; a press beside its handles draws the next one)
                    if stays {
                        d.selected = Some(id);
                    }
                    Done::Changed
                } else {
                    Done::Nothing
                }
            }
            Drag::Crop { .. } => {
                let Some(r) = d.crop_draft.take() else { return Done::Nothing };
                if r.width() >= 8.0 * unit && r.height() >= 8.0 * unit {
                    d.push_undo();
                    d.set_sel(r);
                    Done::Changed
                } else {
                    Done::Nothing
                }
            }
            Drag::MoveItem { id, pushed, was_selected, .. } => {
                // a click on a text or numbered marker that was already selected types into it again
                if !pushed && was_selected && matches!(d.item(id).map(|i| &i.kind), Some(Kind::Text { .. } | Kind::Number { .. })) {
                    d.edit_text(id);
                }
                if pushed { Done::Changed } else { Done::Nothing }
            }
            Drag::Select { .. } => Done::Nothing,
            Drag::Label { pushed, .. } | Drag::Width { pushed, .. } | Drag::GripItem { pushed, .. } | Drag::Slide { pushed, .. } | Drag::ResizeSel { pushed, .. } | Drag::MoveSel { pushed, .. } => {
                if pushed { Done::Changed } else { Done::Nothing }
            }
        }
    }

    /// Whether the area's rectangle is being dragged out.
    pub fn choosing_area(&self) -> bool {
        matches!(self.drag, Drag::Area { .. })
    }

    /// The piece whose size or shown part is being dragged.
    pub fn resizing_piece(&self) -> Option<u32> {
        match &self.drag {
            Drag::GripItem { id, orig, .. } if matches!(orig.kind, Kind::Piece { .. }) => Some(*id),
            Drag::Slide { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// Whether a piece is being moved.
    pub fn moving_piece(&self, d: &Doc) -> bool {
        matches!(&self.drag, Drag::MoveItem { id, pushed: true, .. } if d.item(*id).is_some_and(|i| matches!(i.kind, Kind::Piece { .. })))
    }

    /// The button was let go somewhere that is not ours, or Escape came: whatever was being shaped is dropped.
    pub fn abort(&mut self, d: &mut Doc) {
        d.draft = None;
        d.crop_draft = None;
        d.fill_draft = None;
        self.drag = Drag::Idle;
    }
}

/// The tip of a call-out that is being drawn: the first of its usual places that lies inside the snip, else pushed into it.
fn point_somewhere(b: &mut Boxed, sel: Rect) {
    let (l, t) = (b.r.l, b.r.t);
    let places = b.form.default_tips(b.r.width(), b.r.height()).map(|p| (l + p.0, t + p.1));
    let within = FRect::of(sel);
    // (a box about as large as the snip leaves no usual place: the first that, pushed into the snip, is still clear of the box)
    let clear = b.r.inflate(b.r.width().min(b.r.height()) * 0.1);
    let tip = places.into_iter().find(|p| within.contains(*p)).unwrap_or_else(|| {
        let mut pushed = places.into_iter().map(|p| clamp_into(p, &sel));
        pushed.find(|p| !clear.contains(*p)).unwrap_or_else(|| clamp_into(places[0], &sel))
    });
    *b = b.with_tip(tip);
}

/// A shape that is not just a click.
fn big_enough(it: &Item, unit: f32) -> bool {
    let min = CLICK_PX * unit;
    match &it.kind {
        Kind::Arrow(s) | Kind::Line(s) => dist(s.a, s.b) >= min,
        Kind::Boxed(b) => b.r.width() >= min && b.r.height() >= min,
        Kind::Spotlight(r) | Kind::Censor { r, .. } => r.width() >= min && r.height() >= min,
        Kind::Pencil(v) | Kind::Marker(v) => v.len() >= 2,
        // (a click of the eraser rubs out a dot)
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::line::Shape;
    use crate::annot::model::{Color, STROKES};
    use crate::annot::shapes::Form;

    fn doc() -> Doc {
        Doc::new(Rect::new(100, 100, 500, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0))
    }

    fn drag(g: &mut Gesture, d: &mut Doc, from: PtF, to: PtF, shift: bool) -> Done {
        g.press(d, from, shift);
        g.moved(d, ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), shift);
        g.released(d, to, shift)
    }

    /// A 100 x 60 piece at (200, 200) of a snip from (100, 100) to (500, 400), selected.
    fn with_piece(d: &mut Doc) -> u32 {
        let it = d.new_item(Kind::piece((200.0, 200.0), Bitmap::new(100, 60, vec![255; 24_000])));
        let id = d.add(it);
        d.selected = Some(id);
        id
    }

    fn piece_rect(d: &Doc) -> (f32, f32, f32, f32) {
        let r = d.items[0].picture_rect();
        (r.l, r.t, r.r, r.b)
    }

    fn pull(d: &mut Doc, from: PtF, to: PtF) {
        let mut g = Gesture::default();
        g.press(d, from, false);
        g.moved(d, to, false);
        g.released(d, to, false);
    }

    fn shown_part(d: &Doc) -> (u32, u32, u32, u32) {
        let Kind::Piece { shown: s, .. } = &d.items[0].kind else { panic!() };
        (s.x, s.y, s.w, s.h)
    }

    #[test]
    fn a_side_of_a_piece_cuts_it_off_and_brings_it_back_and_no_further() {
        // (side grip, dragged by, the rectangle then, the part of the bitmap then)
        for (grip, by, rect, part) in [
            ((300.0, 230.0), (-40.0, 7.0), (200.0, 200.0, 260.0, 260.0), (0, 0, 60, 60)),
            ((200.0, 230.0), (40.0, 7.0), (240.0, 200.0, 300.0, 260.0), (40, 0, 60, 60)),
            ((250.0, 200.0), (7.0, 20.0), (200.0, 220.0, 300.0, 260.0), (0, 20, 100, 40)),
            ((250.0, 260.0), (7.0, -20.0), (200.0, 200.0, 300.0, 240.0), (0, 0, 100, 40)),
        ] {
            let mut d = doc();
            with_piece(&mut d);
            d.tool = Tool::Select;
            d.toggle_crop();
            let to = (grip.0 + by.0, grip.1 + by.1);
            pull(&mut d, grip, to);
            assert_eq!((piece_rect(&d), shown_part(&d)), (rect, part), "{grip:?}");
            // far outward again: the whole picture, not more
            let back = (to.0 - 10.0 * by.0, to.1 - 10.0 * by.1);
            pull(&mut d, to, if by.0.abs() > by.1.abs() { (back.0, to.1) } else { (to.0, back.1) });
            assert_eq!((piece_rect(&d), shown_part(&d)), ((200.0, 200.0, 300.0, 260.0), (0, 0, 100, 60)), "{grip:?}");
            d.undo();
            assert_eq!(shown_part(&d), part, "one step a drag");
        }
    }

    #[test]
    fn a_corner_crops_two_edges_and_a_drag_inside_slides_the_picture_under_the_frame() {
        let mut d = doc();
        with_piece(&mut d);
        d.tool = Tool::Select;
        d.toggle_crop();
        pull(&mut d, (300.0, 260.0), (260.0, 240.0));
        assert_eq!((piece_rect(&d), shown_part(&d)), ((200.0, 200.0, 260.0, 240.0), (0, 0, 60, 40)));
        // the picture goes left and up: its right and lower part comes into the frame, no further than its edges
        pull(&mut d, (230.0, 220.0), (220.0, 215.0));
        assert_eq!((piece_rect(&d), shown_part(&d)), ((200.0, 200.0, 260.0, 240.0), (10, 5, 60, 40)));
        pull(&mut d, (230.0, 220.0), (100.0, 100.0));
        assert_eq!(shown_part(&d), (40, 20, 60, 40));
        d.undo();
        assert_eq!((shown_part(&d), d.cropping().is_some()), ((10, 5, 60, 40), true), "one step a slide");
    }

    #[test]
    fn crop_mode_ends_by_escape_a_press_outside_or_losing_the_piece_and_outside_it_the_sides_are_no_handles() {
        let mut d = doc();
        let id = with_piece(&mut d);
        d.tool = Tool::Select;
        assert_eq!(d.grips_of(d.item(id).unwrap()).len(), 4);
        d.toggle_crop();
        assert_eq!(d.grips_of(d.item(id).unwrap()).len(), 8);
        assert!(d.escape());
        assert_eq!((d.cropping(), d.selected), (None, Some(id)));
        d.toggle_crop();
        pull(&mut d, (400.0, 350.0), (420.0, 370.0));
        assert_eq!((d.cropping(), d.selected, piece_rect(&d)), (None, Some(id), (200.0, 200.0, 300.0, 260.0)), "the press only leaves");
        d.toggle_crop();
        d.selected = None;
        assert_eq!(d.cropping(), None);
        pull(&mut d, (250.0, 230.0), (250.0, 230.0));
        assert_eq!((d.selected, d.cropping()), (Some(id), None), "clicked again, it is not in crop mode");
    }

    #[test]
    fn a_crop_mark_is_grabbed_wherever_it_is_drawn() {
        let mut d = doc();
        with_piece(&mut d);
        d.tool = Tool::Select;
        d.toggle_crop();
        // far along the lower right bracket's arm, outside the frame
        pull(&mut d, (289.0, 262.0), (269.0, 252.0));
        assert_eq!((shown_part(&d), d.cropping().is_some()), ((0, 0, 80, 50), true));
        // just outside the frame, beside every mark: nothing is done, and the mode stays
        pull(&mut d, (222.0, 197.0), (222.0, 225.0));
        assert_eq!((shown_part(&d), d.cropping().is_some()), ((0, 0, 80, 50), true));
    }

    #[test]
    fn a_drag_that_changes_nothing_is_no_undo_step() {
        let mut d = doc();
        with_piece(&mut d);
        d.tool = Tool::Select;
        d.toggle_crop();
        let steps = d.undo_depth();
        // nothing is hidden: the picture cannot slide, and a side cannot be brought back
        pull(&mut d, (250.0, 230.0), (220.0, 210.0));
        pull(&mut d, (300.0, 230.0), (340.0, 230.0));
        assert_eq!(d.undo_depth(), steps);
    }

    #[test]
    fn a_thin_strip_of_a_shrunk_piece_keeps_its_scale() {
        let snip = Rect::new(0, 0, 2400, 1400);
        let mut d = Doc::new(snip, snip, 1.0, Color(255, 0, 0));
        let it = d.new_item(Kind::piece((100.0, 100.0), Bitmap::new(1920, 1080, vec![255; 1920 * 1080 * 4])));
        let id = d.add(it);
        d.selected = Some(id);
        // shrunk to about 0.53, then cut down to a strip
        pull(&mut d, (2020.0, 1180.0), (1118.0, 672.0));
        d.toggle_crop();
        let (l, t, r, b) = piece_rect(&d);
        pull(&mut d, ((l + r) / 2.0, b), ((l + r) / 2.0, t + 21.0));
        let strip = piece_rect(&d);
        let mid = (strip.1 + strip.3) / 2.0;
        pull(&mut d, (strip.2, mid), (strip.2 - 100.0, mid));
        assert_eq!(piece_rect(&d).2, strip.2 - 100.0, "the edge goes with the pointer");
        pull(&mut d, (strip.2 - 100.0, mid), (strip.2, mid));
        assert_eq!(piece_rect(&d), strip, "and back to what it was");
        pull(&mut d, ((l + r) / 2.0, strip.3), ((l + r) / 2.0, b));
        assert_eq!(piece_rect(&d), (l, t, r, b));
    }

    #[test]
    fn a_crop_keeps_the_scale_a_minimum_and_the_snip_and_a_corner_then_resizes_what_is_shown() {
        let mut d = doc();
        with_piece(&mut d);
        d.tool = Tool::Select;
        // twice as large, then the right half cut off: still twice as large
        pull(&mut d, (300.0, 260.0), (400.0, 320.0));
        d.toggle_crop();
        pull(&mut d, (400.0, 260.0), (300.0, 260.0));
        assert_eq!((piece_rect(&d), shown_part(&d)), ((200.0, 200.0, 300.0, 320.0), (0, 0, 50, 60)));
        d.toggle_crop();
        pull(&mut d, (300.0, 320.0), (250.0, 260.0));
        d.toggle_crop();
        assert_eq!((piece_rect(&d), shown_part(&d)), ((200.0, 200.0, 250.0, 260.0), (0, 0, 50, 60)));
        // as small as it goes
        pull(&mut d, (250.0, 230.0), (100.0, 230.0));
        assert_eq!(shown_part(&d).2, 16);
        // at the snip's right edge a side cannot be brought back past it
        d.nudge((1000.0, 0.0));
        let left = piece_rect(&d).0;
        pull(&mut d, (500.0, 230.0), (900.0, 230.0));
        assert_eq!((piece_rect(&d).0, piece_rect(&d).2, shown_part(&d).2), (left, 500.0, 16));
    }

    #[test]
    fn each_corner_of_a_piece_resizes_it_in_shape_with_the_opposite_one_fixed() {
        for (from, to, want) in [
            ((300., 260.), (350., 270.), (200., 200., 350., 290.)),
            ((200., 200.), (250., 230.), (250., 230., 300., 260.)),
            ((300., 200.), (350., 190.), (200., 170., 350., 260.)),
            ((200., 260.), (150., 270.), (150., 200., 300., 290.)),
        ] {
            let (mut d, mut g) = (doc(), Gesture::default());
            with_piece(&mut d);
            assert_eq!(drag(&mut g, &mut d, from, to, false), Done::Changed);
            assert_eq!(piece_rect(&d), want, "from {from:?}");
            d.undo();
            assert_eq!(piece_rect(&d), (200., 200., 300., 260.), "one step");
        }
    }

    #[test]
    fn a_resized_piece_neither_flips_nor_vanishes_nor_leaves_the_snip_and_comes_back_as_it_was() {
        let (mut d, mut g) = (doc(), Gesture::default());
        with_piece(&mut d);
        // far beyond the opposite corner: the shorter side stops at the minimum
        drag(&mut g, &mut d, (300., 260.), (110., 110.), false);
        assert_eq!(piece_rect(&d), (200., 200., 227., 216.));
        // back by as far as it came: its own size
        drag(&mut g, &mut d, (227., 216.), (300., 260.), false);
        assert_eq!(piece_rect(&d), (200., 200., 300., 260.));
        drag(&mut g, &mut d, (300., 260.), (900., 900.), false);
        assert_eq!(piece_rect(&d), (200., 200., 500., 380.), "the right edge of the snip stops it");
    }

    #[test]
    fn a_tiny_piece_is_moved_by_its_middle_and_a_lifted_one_is_resized_with_the_area_tool() {
        let (mut d, mut g) = (doc(), Gesture::default());
        let it = d.new_item(Kind::piece((200.0, 200.0), Bitmap::new(6, 6, vec![255; 144])));
        let id = d.add(it);
        d.selected = Some(id);
        drag(&mut g, &mut d, (203., 203.), (253., 253.), false);
        assert_eq!(piece_rect(&d), (250., 250., 256., 256.));
        let (mut d, mut g) = (doc(), Gesture::default());
        with_piece(&mut d);
        d.tool = Tool::Area;
        drag(&mut g, &mut d, (300., 260.), (350., 290.), false);
        assert_eq!(piece_rect(&d), (200., 200., 350., 290.));
    }

    #[test]
    fn a_dragged_rectangle_becomes_one_item_and_one_undo_step() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        assert_eq!(drag(&mut g, &mut d, (150., 150.), (300., 250.), false), Done::Changed);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].kind, Kind::rect(FRect { l: 150., t: 150., r: 300., b: 250. }));
        assert_eq!(d.items[0].width, STROKES[1]);
        assert!(d.draft.is_none());
        d.undo();
        assert!(d.items.is_empty());
    }

    #[test]
    fn a_click_with_a_drawing_tool_draws_nothing_and_a_press_outside_the_snip_does_nothing() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Line;
        assert_eq!(drag(&mut g, &mut d, (200., 200.), (201., 201.), false), Done::Nothing);
        assert!(d.items.is_empty() && !d.can_undo());
        assert_eq!(drag(&mut g, &mut d, (50., 50.), (90., 90.), false), Done::Nothing, "outside");
        assert!(d.items.is_empty());
    }

    #[test]
    fn shift_makes_a_square_a_straight_line_and_a_clamped_drag_stays_in_the_snip() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Ellipse;
        drag(&mut g, &mut d, (150., 150.), (260., 190.), true);
        let Kind::Boxed(Boxed { r, form: Form::Ellipse, .. }) = d.items[0].kind else { panic!() };
        assert_eq!((r.width(), r.height()), (110., 110.));
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 300.), (300., 310.), true);
        let Kind::Line(Shape { b, .. }) = d.items[1].kind else { panic!() };
        assert!((b.1 - 300.).abs() < 1e-3, "horizontal: {b:?}");
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (450., 350.), (900., 900.), false);
        let Kind::Boxed(ref b) = d.items[2].kind else { panic!() };
        let r = b.r;
        assert_eq!((r.r, r.b), (500., 400.), "the far corner is held at the snip's corner");
    }

    #[test]
    fn a_pencil_collects_points_and_the_marker_too() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Pencil;
        g.press(&mut d, (150., 150.), false);
        for i in 1..10 {
            g.moved(&mut d, (150. + 10. * i as f32, 150. + (i % 3) as f32 * 5.), false);
        }
        g.released(&mut d, (250., 160.), false);
        let Kind::Pencil(v) = &d.items[0].kind else { panic!() };
        assert!(v.len() >= 10, "{} points", v.len());
    }

    #[test]
    fn the_select_tool_picks_moves_and_resizes_an_item_each_as_one_step() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (300., 250.), false);
        d.tool = Tool::Select;
        // a click on the border selects, and moves nothing: no step
        let steps = d.can_undo();
        g.press(&mut d, (200., 150.), false);
        assert_eq!(g.released(&mut d, (200., 150.), false), Done::Nothing);
        assert_eq!(d.selected, Some(d.items[0].id));
        assert!(steps && d.undo_depth() == 1);
        // a drag moves it
        assert_eq!(drag(&mut g, &mut d, (200., 150.), (230., 180.), false), Done::Changed);
        assert_eq!(d.items[0].kind, Kind::rect(FRect { l: 180., t: 180., r: 330., b: 280. }));
        assert_eq!(d.undo_depth(), 2);
        // its handle resizes it
        assert_eq!(drag(&mut g, &mut d, (330., 280.), (400., 350.), false), Done::Changed);
        assert_eq!(d.items[0].kind, Kind::rect(FRect { l: 180., t: 180., r: 400., b: 350. }));
        d.undo();
        assert_eq!(d.items[0].kind, Kind::rect(FRect { l: 180., t: 180., r: 330., b: 280. }));
    }

    #[test]
    fn a_press_on_the_snips_handle_resizes_the_snip_with_any_tool_and_is_undone() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        assert_eq!(drag(&mut g, &mut d, (500., 400.), (600., 450.), false), Done::Changed);
        assert!(d.items.is_empty(), "it was the handle, not a rectangle");
        assert_eq!(d.sel, Rect::new(100, 100, 600, 450));
        // past the screen's edge it is held
        drag(&mut g, &mut d, (600., 450.), (5000., 5000.), false);
        assert_eq!(d.sel, Rect::new(100, 100, 1920, 1080));
        d.undo();
        d.undo();
        assert_eq!(d.sel, Rect::new(100, 100, 500, 400));
    }

    #[test]
    fn an_empty_place_with_the_select_tool_moves_the_snip_and_keeps_it_on_the_screen() {
        let (mut d, mut g) = (doc(), Gesture::default());
        assert_eq!(drag(&mut g, &mut d, (300., 250.), (350., 280.), false), Done::Changed);
        assert_eq!(d.sel, Rect::new(150, 130, 550, 430));
        drag(&mut g, &mut d, (350., 280.), (5000., 5000.), false);
        assert_eq!((d.sel.width(), d.sel.height()), (400, 300));
        assert_eq!((d.sel.right, d.sel.bottom), (1920, 1080));
        // a click only deselects
        let n = d.undo_depth();
        g.press(&mut d, (700., 700.), false);
        assert_eq!(g.released(&mut d, (700., 700.), false), Done::Nothing);
        assert_eq!(d.undo_depth(), n);
    }

    #[test]
    fn crop_shrinks_the_snip_to_the_dragged_rectangle_and_can_be_undone() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Crop;
        g.press(&mut d, (200., 200.), false);
        g.moved(&mut d, (300., 300.), false);
        assert!(d.crop_draft.is_some(), "shown while dragging");
        assert_eq!(g.released(&mut d, (350., 320.), false), Done::Changed);
        assert!(d.crop_draft.is_none());
        assert_eq!(d.sel, Rect::new(200, 200, 350, 320));
        d.undo();
        assert_eq!(d.sel, Rect::new(100, 100, 500, 400));
        // a crop that is only a click changes nothing
        drag(&mut g, &mut d, (200., 200.), (203., 203.), false);
        assert_eq!(d.sel, Rect::new(100, 100, 500, 400));
    }

    #[test]
    fn the_text_tool_starts_typing_where_clicked_and_again_in_a_text_it_hits() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Text;
        g.press(&mut d, (200., 200.), false);
        g.released(&mut d, (200., 200.), false);
        let id = d.editing().expect("typing");
        d.type_text("hello");
        // a click elsewhere ends it and starts another
        g.press(&mut d, (400., 350.), false);
        g.released(&mut d, (400., 350.), false);
        assert_ne!(d.editing(), Some(id));
        d.finish_edit();
        assert_eq!(d.items.len(), 1, "the empty one is gone");
        // clicking the text edits it
        g.press(&mut d, (205., 205.), false);
        assert_eq!(d.editing(), Some(id));
    }

    #[test]
    fn the_number_tool_numbers_one_two_three() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Number;
        for k in 0..3 {
            let x = 150. + 60. * k as f32;
            g.press(&mut d, (x, 200.), false);
            assert_eq!(g.released(&mut d, (x, 200.), false), Done::Changed);
        }
        let ns: Vec<u32> = d.items.iter().filter_map(|i| if let Kind::Number { n, arrow, .. } = i.kind { assert_eq!(arrow, None); Some(n) } else { None }).collect();
        assert_eq!(ns, vec![1, 2, 3]);
        // undo restores next_number
        assert!(d.undo());
        assert_eq!(d.next_number(), 3);
    }

    #[test]
    fn dragging_a_number_adds_an_arrow_shift_constrains_and_pulling_back_or_aborting_cancels() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Number;
        // drag places circle with arrow; Shift constrains to 45 deg
        assert_eq!(drag(&mut g, &mut d, (150., 200.), (260., 208.), true), Done::Changed);
        let Kind::Number { at, n, arrow: Some(tip), .. } = d.items[0].kind else { panic!("expected arrow") };
        assert_eq!((at, n), ((150., 200.), 1));
        assert!((tip.1 - 200.).abs() < 1e-3, "Shift snaps to horizontal: {tip:?}");

        // dragging out then back inside the circle cancels the arrow
        g.press(&mut d, (200., 250.), false);
        g.moved(&mut d, (320., 250.), false);
        assert!(matches!(d.draft.as_ref().map(|i| &i.kind), Some(Kind::Number { arrow: Some(_), .. })));
        g.moved(&mut d, (204., 250.), false);
        assert!(matches!(d.draft.as_ref().map(|i| &i.kind), Some(Kind::Number { arrow: None, .. })));
        assert_eq!(g.released(&mut d, (204., 250.), false), Done::Changed);
        assert_eq!(d.items[1].kind, Kind::number((200., 250.), 2, None));

        // Escape/abort during drag does not increment next_number
        assert_eq!(d.next_number(), 3);
        g.press(&mut d, (300., 250.), false);
        g.moved(&mut d, (380., 250.), false);
        g.abort(&mut d);
        assert!(d.draft.is_none());
        assert_eq!(d.items.len(), 2);
        assert_eq!(d.next_number(), 3);
    }

    #[test]
    fn the_picker_answers_with_the_point_it_was_released_at() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Picker;
        g.press(&mut d, (222., 233.), false);
        assert_eq!(g.released(&mut d, (224., 235.), false), Done::Pick((224., 235.)));
        assert!(d.items.is_empty() && !d.can_undo());
    }

    #[test]
    fn the_fill_tool_tells_a_click_from_a_box() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Fill;
        g.press(&mut d, (120.0, 120.0), false);
        assert_eq!(g.released(&mut d, (120.0, 120.0), false), Done::Fill { from: (120.0, 120.0), within: None });
        g.press(&mut d, (120.0, 120.0), false);
        g.moved(&mut d, (150.0, 130.0), false);
        assert!(d.fill_draft.is_some());
        let Done::Fill { from, within: Some(r) } = g.released(&mut d, (150.0, 130.0), true) else { panic!() };
        assert_eq!((from, r.width(), r.height()), ((120.0, 120.0), 30.0, 30.0), "Shift squares it");
        assert!(d.fill_draft.is_none());
        g.press(&mut d, (120.0, 120.0), false);
        g.moved(&mut d, (150.0, 150.0), false);
        g.abort(&mut d);
        assert!(d.fill_draft.is_none() && !g.active());
        // a straight drag is an empty box, never a click (which would fill the whole connected area)
        g.press(&mut d, (120.0, 120.0), false);
        let Done::Fill { within: Some(r), .. } = g.released(&mut d, (200.0, 120.0), false) else { panic!() };
        assert_eq!(r.height(), 0.0);
    }

    #[test]
    fn a_grip_drags_one_end_of_an_arrow() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        drag(&mut g, &mut d, (150., 150.), (300., 150.), false);
        d.tool = Tool::Select;
        g.press(&mut d, (225., 150.), false);
        g.released(&mut d, (225., 150.), false);
        assert_eq!(drag(&mut g, &mut d, (300., 150.), (300., 250.), false), Done::Changed);
        assert_eq!(d.items[0].kind, Kind::arrow((150., 150.), (300., 250.)));
    }

    #[test]
    fn select_click_on_already_selected_number_enters_label_edit_mode() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Number;
        g.press(&mut d, (200., 200.), false);
        g.released(&mut d, (200., 200.), false);
        let id = d.items[0].id;

        d.tool = Tool::Select;
        // first click selects it
        g.press(&mut d, (200., 200.), false);
        assert_eq!(g.released(&mut d, (200., 200.), false), Done::Nothing);
        assert_eq!(d.selected, Some(id));
        assert_eq!(d.editing(), None);

        // second click on already-selected marker enters label edit mode
        g.press(&mut d, (200., 200.), false);
        assert_eq!(g.released(&mut d, (200., 200.), false), Done::Nothing);
        assert_eq!(d.editing(), Some(id));
        d.type_text("Step one");
        d.finish_edit();
        let Kind::Number { label, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(label, "Step one");
    }

    /// A text with a few words, being typed, with the text tool.
    fn typing(d: &mut Doc) -> u32 {
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        d.edit(|e| e.paste("hello world again"));
        id
    }

    #[test]
    fn a_click_inside_the_text_being_typed_places_the_caret_and_a_drag_selects() {
        let (mut d, mut g) = (doc(), Gesture::default());
        let id = typing(&mut d);
        let b = d.item(id).unwrap().bounds();
        let mid = (b.t + b.b) / 2.0;
        g.press(&mut d, (b.l + 1.0, mid), false);
        g.released(&mut d, (b.l + 1.0, mid), false);
        assert_eq!(d.editing(), Some(id), "typing goes on");
        assert_eq!(d.editor().unwrap().caret(), 0);
        drag(&mut g, &mut d, (b.l + 1.0, mid), (b.r - 1.0, mid), false);
        assert_eq!(d.editor().unwrap().selected(), "hello world again");
        g.press(&mut d, (b.l + 1.0, mid), false);
        g.released(&mut d, (b.l + 1.0, mid), false);
        g.press(&mut d, (b.r - 1.0, mid), true);
        g.released(&mut d, (b.r - 1.0, mid), true);
        assert_eq!(d.editor().unwrap().selected(), "hello world again", "Shift+click extends");
        g.press_counted(&mut d, (b.l + 4.0, mid), false, 2);
        g.released(&mut d, (b.l + 4.0, mid), false);
        assert_eq!(d.editor().unwrap().selected(), "hello", "a double click takes the word, also after the release");
        g.press(&mut d, (b.l + 1.0, b.b + 60.0), false);
        assert_ne!(d.editing(), Some(id), "a press outside ends it");
    }

    #[test]
    fn the_width_grip_wraps_the_text_and_is_one_step() {
        let (mut d, mut g) = (doc(), Gesture::default());
        let id = typing(&mut d);
        d.finish_edit();
        d.tool = Tool::Select;
        d.selected = Some(id);
        let b = d.item(id).unwrap().bounds();
        let grip = d.item(id).unwrap().grips(1.0)[0].1;
        let steps = d.undo_depth();
        assert_eq!(drag(&mut g, &mut d, grip, (b.l + 70.0, grip.1), false), Done::Changed);
        let narrow = d.item(id).unwrap().bounds();
        assert!(narrow.width() < 70.0 && narrow.height() > b.height(), "{narrow:?}");
        assert_eq!(d.undo_depth(), steps + 1);
        d.undo();
        assert_eq!(d.item(id).unwrap().bounds(), b);
    }

    #[test]
    fn the_grip_of_a_text_being_typed_keeps_the_typing_and_works_at_the_snips_edge() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        d.edit(|e| e.paste(&"wide words ".repeat(20)));
        let right = d.sel_f().r;
        let b = d.item(id).unwrap().bounds();
        d.drag_width(id, (right + 100.0, b.t));
        let b = d.item(id).unwrap().bounds();
        assert!((b.r + d.item(id).unwrap().width * 0.35 - right).abs() < 0.01, "no wider than the snip, with room for a background");
        let grip = d.item(id).unwrap().grips(1.0)[0].1;
        drag(&mut g, &mut d, grip, (right - 150.0, grip.1), false);
        assert_eq!(d.editing(), Some(id));
        assert_eq!(d.sel_f().r, right, "the snip was not resized");
        assert!(d.item(id).unwrap().bounds().r < right - 100.0);
        // filled and as wide as it goes, the grip is still on the snip
        d.toggle_background();
        d.drag_width(id, (right + 100.0, b.t));
        assert!(d.item(id).unwrap().grips(1.0)[0].1.0 <= right + 0.01);
        assert!(d.item(id).unwrap().bounds().r <= right + 0.01);
    }


    #[test]
    fn a_double_click_on_nothing_typed_yet_is_harmless() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Text;
        for clicks in [1, 2] {
            g.press_counted(&mut d, (200., 200.), false, clicks);
            g.released(&mut d, (200., 200.), false);
        }
        assert_eq!(d.editor().unwrap().text(), "");
        assert_eq!(d.items.len(), 1);
        d.finish_edit();
        d.tool = Tool::Number;
        drag(&mut g, &mut d, (300., 300.), (300., 300.), false);
        let id = d.items[0].id;
        d.edit_text(id);
        let at = d.item(id).unwrap().grips(1.0).first().map_or((320., 300.), |g| g.1);
        g.press_counted(&mut d, at, false, 2);
        g.released(&mut d, at, false);
    }

    fn line_of(d: &Doc, ix: usize) -> &Shape {
        match &d.items[ix].kind {
            Kind::Line(s) | Kind::Arrow(s) => s,
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn a_new_arrow_stays_selected_and_is_bent_without_changing_the_tool() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        drag(&mut g, &mut d, (150., 200.), (350., 200.), false);
        assert_eq!(d.selected, Some(d.items[0].id));
        drag(&mut g, &mut d, (250., 200.), (250., 260.), false);
        assert_eq!(d.items.len(), 1, "no second arrow");
        assert_eq!(line_of(&d, 0).bends, [(250., 260.)]);
        assert_eq!((line_of(&d, 0).a, line_of(&d, 0).b), ((150., 200.), (350., 200.)));
        // beside its handles the next one is drawn, and is the selected one
        drag(&mut g, &mut d, (150., 300.), (350., 320.), false);
        assert_eq!((d.items.len(), d.selected), (2, Some(d.items[1].id)));
        // a click beside it only lets go of it
        let steps = d.undo_depth();
        drag(&mut g, &mut d, (200., 150.), (200., 150.), false);
        assert_eq!((d.items.len(), d.selected, d.undo_depth()), (2, None, steps));
        // other drawings are not selected, and have no handles under their tool
        d.tool = Tool::Pencil;
        drag(&mut g, &mut d, (150., 150.), (200., 180.), false);
        assert_eq!((d.items.len(), d.selected), (3, None));
    }

    #[test]
    fn a_bend_is_added_moved_and_removed_each_as_one_step_and_a_click_is_none() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 200.), (350., 200.), false);
        d.tool = Tool::Select;
        let steps = d.undo_depth();
        drag(&mut g, &mut d, (250., 200.), (250., 200.), false);
        drag(&mut g, &mut d, (150., 200.), (150., 200.), false);
        assert_eq!((d.undo_depth(), line_of(&d, 0).bends.len()), (steps, 0), "clicks on handles");
        drag(&mut g, &mut d, (250., 200.), (250., 260.), false);
        drag(&mut g, &mut d, (250., 260.), (250., 9000.), false);
        assert_eq!(d.undo_depth(), steps + 2);
        assert_eq!(line_of(&d, 0).bends, [(250., d.sel.bottom as f32)], "kept inside the snip");
        let at = line_of(&d, 0).bends[0];
        g.press_counted(&mut d, at, false, 2);
        g.released(&mut d, at, false);
        assert_eq!((d.undo_depth(), line_of(&d, 0).bends.len()), (steps + 3, 0));
        d.undo();
        assert_eq!(line_of(&d, 0).bends, [at]);
        // dragging an end leaves the bend where it is
        drag(&mut g, &mut d, (350., 200.), (380., 220.), false);
        assert_eq!((line_of(&d, 0).b, line_of(&d, 0).bends[0]), ((380., 220.), at));
    }

    #[test]
    fn a_curve_that_swings_out_of_the_snip_can_still_be_bent() {
        use crate::annot::line::{Choice, Route};
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        d.choose_line(Choice::Route(Route::Curved));
        // (its bow would be at y = 60, the snip begins at 100 and has its own handle at 300, 100)
        drag(&mut g, &mut d, (150., 120.), (450., 120.), false);
        assert!(d.grips_of(&d.items[0]).iter().any(|(_, p)| *p == (300., 120.)));
        drag(&mut g, &mut d, (300., 120.), (300., 180.), false);
        assert_eq!((d.items.len(), line_of(&d, 0).bends.as_slice()), (1, &[(300., 180.)][..]));
    }

    #[test]
    fn a_line_close_to_the_snips_edge_is_bent_at_its_own_middle() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        // (5 px below the snip's top edge, its middle away from the snip's handle at 300, 100)
        drag(&mut g, &mut d, (120., 105.), (240., 105.), false);
        drag(&mut g, &mut d, (180., 105.), (180., 160.), false);
        assert_eq!((d.items.len(), line_of(&d, 0).bends.as_slice()), (1, &[(180., 160.)][..]));
        // one that passes under that handle has its own a little further inside
        drag(&mut g, &mut d, (200., 104.), (400., 104.), false);
        assert!(d.grips_of(&d.items[1]).iter().any(|(_, p)| *p == (300., 120.)));
    }

    #[test]
    fn the_middle_of_an_elbow_is_dragged_and_handles_are_closer_together_when_zoomed_in() {
        use crate::annot::line::{Choice, Route};
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        d.choose_line(Choice::Route(Route::Elbow));
        drag(&mut g, &mut d, (150., 150.), (350., 250.), false);
        drag(&mut g, &mut d, (250., 200.), (300., 210.), false);
        let s = line_of(&d, 0);
        assert_eq!(s.course(), [(150., 150.), (300., 150.), (300., 250.), (350., 250.)]);
        d.choose_line(Choice::Route(Route::Straight));
        d.selected = None;
        // twenty pixels are too short for a handle, until they are eighty on the screen
        drag(&mut g, &mut d, (150., 300.), (170., 300.), false);
        let it = d.items[1].clone();
        assert_eq!(it.grips(d.reach_unit()).len(), 2);
        d.zoom = 4.0;
        assert_eq!(it.grips(d.reach_unit()).len(), 3);
        drag(&mut g, &mut d, (160., 300.), (162., 306.), false);
        assert_eq!(line_of(&d, 1).bends, [(162., 306.)]);
    }

    fn box_of(d: &Doc, ix: usize) -> crate::annot::boxed::Boxed {
        match &d.items[ix].kind {
            Kind::Boxed(b) => b.clone(),
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn a_new_rectangle_stays_selected_and_another_is_drawn_inside_it() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (450., 350.), false);
        assert_eq!(d.selected, Some(d.items[0].id));
        // a handle of it is dragged with the Rectangle tool on
        drag(&mut g, &mut d, (450., 350.), (440., 340.), false);
        assert_eq!((d.items.len(), box_of(&d, 0).r), (1, FRect { l: 150., t: 150., r: 440., b: 340. }));
        // away from the handles: a second one inside it
        drag(&mut g, &mut d, (220., 220.), (300., 280.), false);
        assert_eq!((d.items.len(), d.selected), (2, Some(d.items[1].id)));
        // a click beside it only lets go of it
        let steps = d.undo_depth();
        drag(&mut g, &mut d, (380., 200.), (380., 200.), false);
        assert_eq!((d.items.len(), d.selected, d.undo_depth()), (2, None, steps));
    }

    /// Where the selected item's grip stands.
    fn grip_of(d: &Doc, grip: Grip) -> Option<PtF> {
        let it = d.selected.and_then(|id| d.item(id))?;
        d.grips_of(it).into_iter().find(|(g, _)| *g == grip).map(|(_, p)| p)
    }

    #[test]
    fn the_corner_handle_sets_the_radius_as_one_step_at_any_zoom() {
        for zoom in [1.0, 4.0] {
            let (mut d, mut g) = (doc(), Gesture::default());
            (d.tool, d.zoom) = (Tool::Rect, zoom);
            drag(&mut g, &mut d, (150., 150.), (350., 250.), false);
            let at = grip_of(&d, Grip::Round).expect("a corner handle");
            assert_eq!(at, (150. + 16. / zoom, 150. + 16. / zoom));
            let steps = d.undo_depth();
            drag(&mut g, &mut d, at, (at.0 + 20., at.1 + 20.), false);
            assert_eq!((box_of(&d, 0).look.radius, box_of(&d, 0).r), (20., FRect { l: 150., t: 150., r: 350., b: 250. }), "zoom {zoom}");
            assert_eq!((d.items.len(), d.undo_depth()), (1, steps + 1));
            // not past half the shorter side
            let at = grip_of(&d, Grip::Round).unwrap();
            drag(&mut g, &mut d, at, (340., 240.), false);
            assert_eq!(box_of(&d, 0).look.radius, 50.);
        }
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (190., 250.), false);
        assert_eq!(grip_of(&d, Grip::Round), None, "too narrow");
        assert!(grip_of(&d, Grip::Rotate).is_some());
    }

    #[test]
    fn the_rotation_handle_turns_and_has_a_place_inside_the_snip() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (250., 200.), (350., 260.), false);
        let at = grip_of(&d, Grip::Rotate).unwrap();
        assert_eq!(at, (300., 176.), "above the top side");
        let steps = d.undo_depth();
        // a quarter circle to the right around the middle (300, 230)
        drag(&mut g, &mut d, at, (354., 230.), false);
        assert!((box_of(&d, 0).angle.to_degrees() - 90.0).abs() < 0.01);
        assert_eq!((box_of(&d, 0).r, d.undo_depth()), (FRect { l: 250., t: 200., r: 350., b: 260. }, steps + 1));
        // Shift snaps, and moving keeps the angle
        let at = grip_of(&d, Grip::Rotate).unwrap();
        drag(&mut g, &mut d, at, (340., 270.), true);
        let deg = box_of(&d, 0).angle.to_degrees();
        assert!((deg / 15.0 - (deg / 15.0).round()).abs() < 0.001, "{deg}");
        d.nudge((5.0, 0.0));
        assert_eq!(box_of(&d, 0).angle.to_degrees(), deg);
        // at the snip's top edge: below it; filling the snip's height: inside
        drag(&mut g, &mut d, (150., 100.), (250., 140.), false);
        assert_eq!(grip_of(&d, Grip::Rotate), Some((200., 164.)));
        drag(&mut g, &mut d, (420., 100.), (480., 400.), false);
        assert_eq!(grip_of(&d, Grip::Rotate), Some((450., 124.)));
    }

    #[test]
    fn every_handle_of_a_turned_rectangle_leaves_the_opposite_one_where_it_is() {
        use crate::annot::model::{Handle, handle_points};
        use Handle::*;
        for (h, opposite) in [(N, S), (S, N), (E, W), (W, E), (NE, SW), (SW, NE), (NW, SE), (SE, NW)] {
            let mut b = crate::annot::boxed::Boxed::new(FRect { l: 200., t: 200., r: 320., b: 260. });
            b.angle = 30f32.to_radians();
            let place = |b: &crate::annot::boxed::Boxed, h: Handle| b.to_picture(handle_points(b.r).into_iter().find(|(q, _)| *q == h).unwrap().1);
            let (from, fixed) = (place(&b, h), place(&b, opposite));
            let out = b.resized(h, (from.0 + 17., from.1 - 9.), false);
            assert!(out.r != b.r && out.angle == b.angle, "{h:?}");
            assert!(dist(place(&out, opposite), fixed) < 0.01, "{h:?}: {:?} {:?}", place(&out, opposite), fixed);
        }
    }

    fn double(g: &mut Gesture, d: &mut Doc, p: PtF) {
        for clicks in [1, 2] {
            g.press_counted(d, p, false, clicks);
            g.released(d, p, false);
        }
    }

    #[test]
    fn a_double_click_types_into_a_rectangle_and_the_first_click_draws_nothing() {
        for tool in [Tool::Rect, Tool::Select] {
            let (mut d, mut g) = (doc(), Gesture::default());
            d.tool = Tool::Rect;
            drag(&mut g, &mut d, (150., 150.), (450., 350.), false);
            d.tool = tool;
            d.selected = None;
            let steps = d.undo_depth();
            double(&mut g, &mut d, (300., 250.));
            assert_eq!((d.editing(), d.items.len()), (Some(d.items[0].id), 1), "{tool:?}");
            d.type_text("Old");
            d.edit(|e| e.type_text("\n"));
            d.type_text("value");
            // inside the open text a press places the caret, and a double click takes the word
            let b = box_of(&d, 0);
            let row = &b.layout.rows[1];
            let word = (b.text_origin(STROKES[1]).0 + row.runs[0].x + 3.0, b.text_origin(STROKES[1]).1 + row.top + 4.0);
            double(&mut g, &mut d, word);
            assert_eq!(d.editor().map(|e| e.selected().to_string()), Some("value".to_string()), "{tool:?}");
            assert!(d.escape() && d.editing().is_none(), "Escape ends the typing and no more");
            assert_eq!((box_of(&d, 0).text, d.undo_depth()), ("Old\nvalue".to_string(), steps + 1), "one step");
            // picked by its text
            assert!(d.items[0].hit(word, 1.0));
            assert!(d.undo());
            assert_eq!(box_of(&d, 0).text, "");
        }
    }

    #[test]
    fn a_rectangle_emptied_or_left_empty_stays_without_text_or_step() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (450., 350.), false);
        let before = d.items[0].clone();
        let steps = d.undo_depth();
        double(&mut g, &mut d, (300., 250.));
        d.type_text("  ");
        d.finish_edit();
        assert_eq!((d.items.clone(), d.undo_depth()), (vec![before], steps));
        double(&mut g, &mut d, (300., 250.));
        d.type_text("x");
        d.finish_edit();
        double(&mut g, &mut d, (300., 250.));
        d.backspace();
        d.finish_edit();
        assert_eq!((d.items.len(), box_of(&d, 0).text, d.undo_depth()), (1, String::new(), steps + 2));
    }

    #[test]
    fn what_lies_inside_a_rectangle_keeps_its_own_double_click() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (120., 120.), (480., 380.), false);
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 200.), (450., 200.), false);
        drag(&mut g, &mut d, (300., 200.), (300., 250.), false);
        d.tool = Tool::Text;
        g.press(&mut d, (160., 300.), false);
        d.type_text("note");
        d.finish_edit();
        let text = d.items[2].id;
        d.tool = Tool::Select;
        // the text
        double(&mut g, &mut d, (170., 310.));
        assert_eq!(d.editing(), Some(text));
        d.finish_edit();
        // the bend point: taken out, as without the rectangle
        d.selected = Some(d.items[1].id);
        double(&mut g, &mut d, (300., 250.));
        assert!(line_of(&d, 1).bends.is_empty() && d.editing().is_none());
        // beside them: the rectangle
        d.selected = None;
        double(&mut g, &mut d, (400., 340.));
        assert_eq!(d.editing(), Some(d.items[0].id));
    }

    #[test]
    fn the_bars_size_leaves_the_letters_alone_and_resizing_wraps_them_again() {
        use crate::annot::boxed::{BoxChoice, TextSize};
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (120., 150.), (480., 350.), false);
        double(&mut g, &mut d, (300., 250.));
        d.type_text("a sentence that is long enough to wrap");
        d.finish_edit();
        d.selected = Some(d.items[0].id);
        d.set_size(0);
        assert_eq!((d.items[0].width, box_of(&d, 0).em), (STROKES[0], 22.0));
        let b = box_of(&d, 0);
        assert_eq!(b.layout.width, b.inner(STROKES[0]).width(), "a thinner border leaves the text more room");
        d.choose_box(BoxChoice::Size(TextSize::XL));
        assert_eq!((d.items[0].width, box_of(&d, 0).em), (STROKES[0], 44.0));
        let rows = box_of(&d, 0).layout.rows.len();
        assert_eq!(d.tool, Tool::Rect);
        drag(&mut g, &mut d, (480., 250.), (300., 250.), false);
        assert!(box_of(&d, 0).layout.rows.len() > rows, "{rows}");
        // higher than the box: past the side away from the alignment, and the rectangle keeps its size
        let b = box_of(&d, 0);
        assert!(b.layout.height > b.r.height());
        d.choose_box(BoxChoice::Down(crate::annot::text_layout::Align::Start));
        let top = box_of(&d, 0);
        assert_eq!((top.text_origin(STROKES[0]).1, top.r), (top.inner(STROKES[0]).t.round(), b.r));
    }

    #[test]
    fn a_letter_of_a_turned_rectangle_is_clicked_where_it_shows() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (450., 350.), false);
        double(&mut g, &mut d, (300., 250.));
        d.type_text("turned words");
        let b = box_of(&d, 0);
        for deg in [45.0f32, 180.0] {
            let mut turned = b.clone();
            turned.angle = deg.to_radians();
            let item = Item { kind: Kind::Boxed(turned.clone()), ..d.items[0].clone() };
            d.replace_item(item.id, item);
            // before the second word
            let (x, row) = turned.layout.caret(7);
            let origin = turned.text_origin(STROKES[1]);
            let p = turned.to_picture((origin.0 + x + 0.5, origin.1 + turned.layout.rows[row].top + 5.0));
            assert!(d.in_open_text(p));
            assert_eq!(d.text_position(p), Some(7), "{deg}");
        }
    }

    #[test]
    fn a_rectangles_text_takes_the_style_strip_and_is_picked_where_it_reaches_out() {
        let (mut d, mut g) = (doc(), Gesture::default());
        (d.tool, d.markdown) = (Tool::Rect, true);
        drag(&mut g, &mut d, (200., 200.), (300., 240.), false);
        double(&mut g, &mut d, (250., 220.));
        d.type_text("**bold** words that reach far out of so small a box");
        assert_eq!(d.styles_offered(), Some(true));
        let b = box_of(&d, 0);
        assert!(b.md && b.layout.rows.iter().flat_map(|r| &r.runs).any(|r| r.face.weight == 700));
        d.finish_edit();
        let below = (250.0, b.text_origin(STROKES[1]).1 + b.layout.height - 4.0);
        assert!(below.1 > b.r.b && d.items[0].hit(below, 1.0), "picked by the text outside the border");
    }

    fn shapes_tool(id: &str) -> (Doc, Gesture) {
        let mut d = doc();
        (d.tool, d.shape) = (Tool::Shape, crate::annot::shapes::entry_named(id).unwrap());
        (d, Gesture::default())
    }

    #[test]
    fn a_shape_is_drawn_upright_in_every_direction_and_a_click_draws_none() {
        let corners = [(150., 150.), (300., 250.)];
        let (a, z) = (corners[0], corners[1]);
        for (from, to) in [(a, z), (z, a), ((a.0, z.1), (z.0, a.1)), ((z.0, a.1), (a.0, z.1))] {
            let (mut d, mut g) = shapes_tool("triangle");
            drag(&mut g, &mut d, from, to, false);
            let b = box_of(&d, 0);
            assert_eq!((b.r, b.angle, b.form), (FRect { l: 150., t: 150., r: 300., b: 250. }, 0.0, Form::Triangle), "{from:?}");
            assert_eq!(d.selected, Some(d.items[0].id));
        }
        let (mut d, mut g) = shapes_tool("triangle");
        drag(&mut g, &mut d, (200., 200.), (201., 201.), false);
        assert!(d.items.is_empty() && !d.can_undo());
        let (mut d, mut g) = shapes_tool("roundrect");
        for i in 0..3 {
            let x = 110.0 + 120.0 * i as f32;
            drag(&mut g, &mut d, (x, 150.), (x + 90.0, 250.), false);
        }
        assert!((0..3).all(|i| box_of(&d, i).radius() > 0.0 && box_of(&d, i).radius() == box_of(&d, 0).radius()));
    }

    #[test]
    fn a_new_call_outs_tip_is_in_the_snip_and_outside_its_body_wherever_the_box_is() {
        for id in ["bubblerect", "bubblecloud", "callout1", "boxaccentcallout2"] {
            for x in [110.0, 250.0, 400.0] {
                for y in [110.0, 220.0, 330.0] {
                    let (mut d, mut g) = shapes_tool(id);
                    drag(&mut g, &mut d, (x, y), (x + 90.0, y + 60.0), false);
                    let b = box_of(&d, 0);
                    let tip = b.tip_at().unwrap();
                    assert!(d.sel_f().contains(tip) && !b.in_body(tip), "{id} at {x},{y}: {tip:?}");
                }
            }
        }
    }

    #[test]
    fn a_box_as_wide_as_the_snip_still_gets_its_tip_outside_itself() {
        for id in ["callout1", "bubblerect"] {
            let (mut d, mut g) = shapes_tool(id);
            // (no usual place is inside the snip sideways; there is room above)
            drag(&mut g, &mut d, (450., 300.), (100., 400.), false);
            let b = box_of(&d, 0);
            let tip = b.tip_at().unwrap();
            assert!(d.sel_f().contains(tip) && !b.r.inflate(5.0).contains(tip), "{id}: {tip:?} at {:?}", b.r);
        }
    }

    fn grip(d: &Doc, which: impl Fn(Grip) -> bool) -> PtF {
        d.grips_of(&d.items[0]).into_iter().find(|(g, _)| which(*g)).unwrap().1
    }

    fn near(a: PtF, b: PtF) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn the_tip_is_dragged_alone_moves_with_its_call_out_and_stays_when_it_is_resized() {
        for degrees in [0.0f32, 30.0, 90.0] {
            let (mut d, mut g) = shapes_tool("callout1");
            drag(&mut g, &mut d, (250., 200.), (330., 260.), false);
            if let Kind::Boxed(b) = &mut d.items[0].kind {
                b.angle = degrees.to_radians();
            }
            let (r, steps) = (box_of(&d, 0).r, d.undo_depth());
            let from = grip(&d, |g| g == Grip::Tip);
            drag(&mut g, &mut d, from, (150., 350.), false);
            assert!(near(box_of(&d, 0).tip_at().unwrap(), (150., 350.)), "{degrees}");
            assert_eq!((box_of(&d, 0).r, d.undo_depth()), (r, steps + 1), "the box stays, one step");
            assert!(d.undo());
            assert!(near(box_of(&d, 0).tip_at().unwrap(), from));
            assert!(d.redo());
            d.selected = Some(d.items[0].id);
            let handles: Vec<_> = d.grips_of(&d.items[0]).into_iter().filter(|(g, _)| !matches!(g, Grip::Tip | Grip::Rotate | Grip::Round)).collect();
            assert_eq!(handles.len(), 8);
            for (which, at) in handles {
                let before = box_of(&d, 0).r;
                drag(&mut g, &mut d, at, (at.0 + 7.0, at.1 + 5.0), false);
                assert!(box_of(&d, 0).r != before, "{degrees} {which:?} resized");
                assert!(near(box_of(&d, 0).tip_at().unwrap(), (150., 350.)), "{degrees} {which:?}");
                assert!(d.undo());
                d.selected = Some(d.items[0].id);
            }
        }
        // moved by its leader's other end, the tip goes with it
        let (mut d, mut g) = shapes_tool("callout1");
        drag(&mut g, &mut d, (250., 200.), (330., 260.), false);
        let tip = box_of(&d, 0).tip_at().unwrap();
        d.tool = Tool::Select;
        drag(&mut g, &mut d, (270., 200.), (310., 210.), false);
        assert!(near(box_of(&d, 0).tip_at().unwrap(), (tip.0 + 40.0, tip.1 + 10.0)), "{tip:?} {:?}", box_of(&d, 0));
    }

    #[test]
    fn a_tip_in_the_snips_corner_has_its_handle_inside_and_the_snip_stays() {
        let (mut d, mut g) = shapes_tool("bubblerect");
        drag(&mut g, &mut d, (250., 200.), (330., 260.), false);
        let moved = box_of(&d, 0).with_tip((100., 100.));
        d.items[0].kind = Kind::Boxed(moved);
        let (sel, at) = (d.sel, grip(&d, |g| g == Grip::Tip));
        assert!(at.0 > 100.0 && at.1 > 100.0);
        drag(&mut g, &mut d, at, (at.0 + 30.0, at.1 + 30.0), false);
        assert_eq!(d.sel, sel);
        assert!(near(box_of(&d, 0).tip_at().unwrap(), (130., 130.)), "{:?}", box_of(&d, 0).tip_at());
    }

    #[test]
    fn a_double_click_in_a_bare_call_out_types_into_it() {
        let (mut d, mut g) = shapes_tool("barecallout1");
        drag(&mut g, &mut d, (250., 200.), (370., 280.), false);
        d.selected = None;
        double(&mut g, &mut d, (310., 240.));
        assert_eq!(d.editing(), Some(d.items[0].id));
        d.type_text("Here");
        d.finish_edit();
        assert_eq!(box_of(&d, 0).text, "Here");
    }

    // ---- texts on lines

    /// A line from (150, 200) to (310, 200) in a `doc`, drawn with `tool` and left selected.
    fn level_line(g: &mut Gesture, d: &mut Doc, tool: Tool) -> u32 {
        d.tool = tool;
        drag(g, d, (150.0, 200.0), (310.0, 200.0), false);
        d.selected.unwrap()
    }

    fn shape_of(d: &Doc, id: u32) -> Shape {
        let (Kind::Arrow(s) | Kind::Line(s)) = &d.item(id).unwrap().kind else { panic!() };
        s.clone()
    }

    fn name(g: &mut Gesture, d: &mut Doc, at: PtF, text: &str) {
        double(g, d, at);
        d.type_text(text);
        d.finish_edit();
    }

    #[test]
    fn a_double_click_on_a_line_types_with_the_select_arrow_and_line_tools() {
        for (drawn_with, tool) in [(Tool::Arrow, Tool::Select), (Tool::Arrow, Tool::Arrow), (Tool::Line, Tool::Line)] {
            let (mut g, mut d) = (Gesture::default(), doc());
            let id = level_line(&mut g, &mut d, drawn_with);
            d.tool = tool;
            d.selected = (tool != Tool::Arrow).then_some(id);
            // (on the middle, where the handle that bends it stands)
            double(&mut g, &mut d, (230.0, 200.0));
            assert_eq!((d.editing(), d.items.len()), (Some(id), 1), "{tool:?}");
            d.type_text("hi");
            d.finish_edit();
            assert_eq!((shape_of(&d, id).label.text.as_str(), shape_of(&d, id).bends.len()), ("hi", 0));
            // and on its text
            let at = shape_of(&d, id).place_label(d.item(id).unwrap().width).centre;
            double(&mut g, &mut d, at);
            assert_eq!((d.editing(), d.items.len()), (Some(id), 1), "{tool:?} on the text");
        }
    }

    #[test]
    fn a_double_click_on_a_bend_point_still_removes_it_and_types_nothing() {
        let (mut g, mut d) = (Gesture::default(), doc());
        let id = level_line(&mut g, &mut d, Tool::Line);
        drag(&mut g, &mut d, (230.0, 200.0), (230.0, 250.0), false);
        name(&mut g, &mut d, (170.0, 215.0), "x");
        assert_eq!(shape_of(&d, id).bends.len(), 1);
        d.selected = Some(id);
        double(&mut g, &mut d, (230.0, 250.0));
        assert_eq!((shape_of(&d, id).bends.len(), d.editing()), (0, None));
    }

    #[test]
    fn a_text_is_dragged_along_its_line_as_one_step_catching_at_the_middle() {
        let (mut g, mut d) = (Gesture::default(), doc());
        let id = level_line(&mut g, &mut d, Tool::Line);
        name(&mut g, &mut d, (230.0, 200.0), "go");
        let (depth, ends) = (d.undo_depth(), (shape_of(&d, id).a, shape_of(&d, id).b));
        let at = shape_of(&d, id).place_label(4.0).centre;
        // (grabbed beside its middle: it does not jump to the pointer)
        drag(&mut g, &mut d, (at.0 + 3.0, at.1), (at.0 - 37.0, at.1 + 30.0), false);
        let s = shape_of(&d, id);
        assert_eq!((s.a, s.b, s.bends.len(), d.undo_depth()), (ends.0, ends.1, 0, depth + 1));
        assert!((s.place_label(4.0).centre.0 - 190.0).abs() < 1.0, "{:?}", s.label.look.place);
        let at = s.place_label(4.0).centre;
        drag(&mut g, &mut d, at, (at.0 + 44.0, at.1), false);
        assert_eq!(shape_of(&d, id).label.look.place, Place::Centre);
        assert!(d.undo() && d.undo());
        assert_eq!(shape_of(&d, id).label.look.place, Place::Centre);
    }

    #[test]
    fn a_text_on_the_middle_is_dragged_and_not_the_line_bent_and_the_ends_still_win() {
        let (mut g, mut d) = (Gesture::default(), doc());
        let id = level_line(&mut g, &mut d, Tool::Line);
        name(&mut g, &mut d, (230.0, 200.0), "go");
        d.tool = Tool::Select;
        d.choose_label(crate::annot::line::LabelChoice::Side(crate::annot::line::Side::On));
        drag(&mut g, &mut d, (230.0, 200.0), (190.0, 200.0), false);
        assert!(shape_of(&d, id).bends.is_empty());
        assert!(matches!(shape_of(&d, id).label.look.place, Place::At(_)));
        // the end of the line, with the text right beside it
        drag(&mut g, &mut d, (310.0, 200.0), (310.0, 260.0), false);
        assert_eq!(shape_of(&d, id).b, (310.0, 260.0));
    }

    #[test]
    fn a_turned_text_is_dragged_along_its_slanted_line() {
        let (mut g, mut d) = (Gesture::default(), doc());
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 150.), (350., 250.), false);
        let id = d.selected.unwrap();
        name(&mut g, &mut d, (250., 200.), "slanted text");
        d.choose_label(crate::annot::line::LabelChoice::Turn(true));
        let at = shape_of(&d, id).place_label(4.0);
        // (pressed on a letter near its end, which only the turned box holds)
        let press = crate::annot::boxed::turn((at.centre.0 + at.w / 2.0 - 2.0, at.centre.1), at.centre, at.angle);
        drag(&mut g, &mut d, press, (press.0 - 40., press.1 - 20.), false);
        let s = shape_of(&d, id);
        assert!((s.place_label(4.0).along - (at.along - 44.72)).abs() < 1.0, "{:?}", s.label.look.place);
        assert_eq!((s.a, s.b, s.bends.len()), ((150., 150.), (350., 250.), 0));
    }

    #[test]
    fn an_end_and_a_bend_point_win_over_a_text_that_lies_under_them_too() {
        let (mut g, mut d) = (Gesture::default(), doc());
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (200., 200.), (260., 200.), false);
        let id = d.selected.unwrap();
        name(&mut g, &mut d, (230., 200.), "a long name");
        // (just within the handle's reach, and on the text)
        let press = (260., 193.1);
        assert!(shape_of(&d, id).text_at(press, 4.0, 2.0));
        drag(&mut g, &mut d, press, (press.0 + 40., press.1), false);
        assert_eq!((shape_of(&d, id).b, shape_of(&d, id).label.look.place), ((300., 193.1), Place::Centre));
        // a bend point, with the text right above it
        drag(&mut g, &mut d, (250., 196.55), (250., 240.), false);
        let bend = shape_of(&d, id).bends[0];
        let at = shape_of(&d, id).place_label(4.0).centre;
        d.move_label(id, Place::At(0.5));
        let press = (bend.0, bend.1 - 6.9);
        drag(&mut g, &mut d, press, (press.0, press.1 + 30.), false);
        assert_ne!(shape_of(&d, id).bends[0], bend, "{at:?}");
        assert_eq!(shape_of(&d, id).label.look.place, Place::At(0.5));
    }
}
