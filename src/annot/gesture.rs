//! What the pointer does to the document, pure: a press, a move and a release turn into a new item, a moved or resized one, a moved or
//! resized snip rectangle, a crop or a picked colour, according to the tool. The overlay only feeds in positions (device pixels of the
//! virtual screen, as `f32`) and whether Shift is down; every decision is here, where it is tested without a window.
//!
//! History: a drag that changes something is ONE step, taken at the first real movement (a click on an item that moves nothing is not a
//! step), and an item that is drawn is one step when the button comes up.

use super::model::{Doc, FRect, Grip, Handle, Item, Kind, PtF, Tool, constrain_hv, constrain_line, constrain_square, resize_rect};
use crate::rect::Rect;

#[derive(Clone, Debug)]
enum Drag {
    Idle,
    /// A new item is being shaped from `start`.
    Draw { start: PtF, alt: bool },
    /// The crop tool's rectangle.
    Crop { start: PtF },
    MoveItem { id: u32, from: PtF, orig: Item, pushed: bool, was_selected: bool, was_text_tool: bool },
    GripItem { id: u32, grip: Grip, orig: Item, pushed: bool },
    ResizeSel { h: Handle, orig: Rect, pushed: bool },
    MoveSel { from: PtF, orig: Rect, pushed: bool, can_commit: bool },
    /// The picker waits for the release.
    Pick,
    /// Double-click on empty canvas in any tool commits (copy & save) on release.
    CommitOnRelease,
}

/// What a release came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Done {
    Nothing,
    /// The document changed.
    Changed,
    /// A clean click in the empty capture region under Select: copy and save the snip.
    Commit,
    /// The colour at this point is wanted (the pixels are the overlay's).
    Pick(PtF),
}

#[derive(Clone, Debug)]
pub struct Gesture {
    drag: Drag,
    last_click_placed: Option<(std::time::Instant, PtF, u32)>,
    pub snap_indicator: Option<PtF>,
}

impl Default for Gesture {
    fn default() -> Gesture {
        Gesture { drag: Drag::Idle, last_click_placed: None, snap_indicator: None }
    }
}

/// A drag of less than this many pixels (times the unit) is a click.
const CLICK_PX: f32 = 3.0;

fn clamp_into(p: PtF, r: &Rect) -> PtF {
    let x = if p.0.is_finite() { p.0.clamp(r.left as f32, r.right as f32) } else { r.left as f32 };
    let y = if p.1.is_finite() { p.1.clamp(r.top as f32, r.bottom as f32) } else { r.top as f32 };
    (x, y)
}

fn dist(a: PtF, b: PtF) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

impl Gesture {
    /// Whether a button is down on something (the session is then not timed out, and nothing else should happen to the document).
    pub fn active(&self) -> bool {
        !matches!(self.drag, Drag::Idle)
    }

    pub fn press(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        self.press_with_opts(d, p, shift, false, 1);
    }

    pub fn press_with_alt(&mut self, d: &mut Doc, p: PtF, shift: bool, alt: bool) {
        self.press_with_opts(d, p, shift, alt, 1);
    }

    pub fn press_with_opts(&mut self, d: &mut Doc, p: PtF, shift: bool, alt: bool, click_count: usize) {
        let _ = shift;
        let was_editing = d.editing.is_some();
        if was_editing {
            d.finish_edit();
        }
        // the handles of the snip's rectangle come first, whatever the tool
        if let Some(h) = d.sel_handle_at(p) {
            self.drag = Drag::ResizeSel { h, orig: d.sel, pushed: false };
            return;
        }
        let inside_strict = d.sel_f().contains(p);
        let inside = d.sel_f().inflate(d.tolerance()).contains(p);
        let p = clamp_into(p, &d.sel);
        // Left-click separation: drawing tools ALWAYS create a new object so Text/Number can stack freely over Blur/Rect.
        // Object picking & dragging via left-click only happens in `Tool::Select` (or FormatPainter). Right-click selects & drags in any tool.
        if d.tool == Tool::FormatPainter {
            if let Some(id) = d.top_hit(p) {
                if d.copied_format.is_none() {
                    d.copy_format_from(id);
                } else if shift {
                    d.apply_format_to_group(id);
                } else {
                    d.apply_format_to(id);
                }
            }
            self.drag = Drag::Idle;
            return;
        }
        if !alt && d.tool == Tool::Select {
            if let Some(it) = d.selected.and_then(|id| d.item(id)).cloned() {
                let reach = 8.0 * d.unit;
                if let Some((grip, _)) = it.grips().into_iter().find(|(_, q)| dist(*q, p) <= reach) {
                    if grip == Grip::Move {
                        self.drag = Drag::MoveItem { id: it.id, from: p, orig: it, pushed: false, was_selected: true, was_text_tool: false };
                    } else {
                        self.drag = Drag::GripItem { id: it.id, grip, orig: it, pushed: false };
                    }
                    return;
                }
            }
            if let Some(id) = d.top_hit_for_tool(p, d.tool)
                && let Some(orig) = d.item(id).cloned()
            {
                if click_count >= 2 && matches!(orig.kind, Kind::Line { .. }) && d.insert_line_node(id, p) {
                    d.set_tool(Tool::Line);
                    self.drag = Drag::Idle;
                    return;
                }
                let was_selected = d.selected == Some(id);
                d.selected = Some(id);
                d.select_item_tool(&orig);
                // Keep Select active while picking/dragging in Select mode so repeated left-drags keep moving the object.
                d.tool = Tool::Select;
                self.drag = Drag::MoveItem { id, from: p, orig, pushed: false, was_selected, was_text_tool: false };
                return;
            }
        }
        // When a grip (or center Move handle) on the currently selected item is directly grabbed in a drawing tool, act on it immediately.
        if !alt
            && !matches!(d.tool, Tool::Crop | Tool::Picker | Tool::Select)
            && let Some(it) = d.selected.and_then(|id| d.item(id)).cloned()
            && let Some((grip, _)) = it.grips().into_iter().find(|(_, q)| dist(*q, p) <= 8.0 * d.unit)
        {
            if grip == Grip::Move {
                self.drag = Drag::MoveItem { id: it.id, from: p, orig: it, pushed: false, was_selected: true, was_text_tool: false };
            } else {
                self.drag = Drag::GripItem { id: it.id, grip, orig: it, pushed: false };
            }
            return;
        }
        // Double-click on empty canvas (or right on top of the just-placed click-tool item from Click 1) commits immediately in any tool.
        if click_count >= 2 && inside_strict && d.tool != Tool::Select {
            if let Some((when, lp, placed_id)) = self.last_click_placed
                && when.elapsed() <= std::time::Duration::from_millis(450)
                && dist(p, lp) <= CLICK_PX * d.unit * 2.5
                && d.top_hit(p) == Some(placed_id)
                && !matches!(d.item(placed_id).map(|i| &i.kind), Some(Kind::Text { text, .. }) if !text.is_empty())
            {
                self.last_click_placed = None;
                d.undo();
                d.selected = None;
                self.drag = Drag::CommitOnRelease;
                return;
            }
            if d.top_hit(p).is_none() {
                self.last_click_placed = None;
                d.selected = None;
                self.drag = Drag::CommitOnRelease;
                return;
            }
        }
        // Same-tool left-click-drag directly selects & moves an existing object of the SAME tool (cross-tool stacking still creates new).
        if !alt
            && !matches!(d.tool, Tool::Select | Tool::Crop | Tool::Picker | Tool::FormatPainter)
            && let Some(id) = d.top_hit(p)
            && let Some(orig) = d.item(id).cloned()
            && crate::annot::model::tool_of(&orig.kind) == d.tool
        {
            if click_count >= 2 && matches!(orig.kind, Kind::Line { .. }) && d.insert_line_node(id, p) {
                self.drag = Drag::Idle;
                return;
            }
            let was_selected = d.selected == Some(id);
            d.selected = Some(id);
            d.select_item_tool(&orig);
            self.drag = Drag::MoveItem { id, from: p, orig, pushed: false, was_selected, was_text_tool: d.tool == Tool::Text };
            return;
        }
        match d.tool {
            Tool::Select => {
                let had_selected = d.selected.take().is_some();
                let can_commit = inside_strict && !was_editing && !had_selected;
                self.drag = if inside { Drag::MoveSel { from: p, orig: d.sel, pushed: false, can_commit } } else { Drag::Idle };
            }
            _ if !inside => self.drag = Drag::Idle,
            Tool::Text => {
                d.selected = None;
                let frame = if d.text_frame.is_boxed() {
                    d.text_frame
                } else if d.text_boxed {
                    crate::annot::model::TextFrame::Box
                } else {
                    crate::annot::model::TextFrame::Plain
                };
                d.draft = Some(d.new_item(Kind::Text {
                    at: p,
                    text: String::new(),
                    ext: (0.0, 0.0),
                    box_width: None,
                    box_height: None,
                    style: d.text_style,
                    spans: Vec::new(),
                    align: d.text_align,
                    tail: None,
                    font: d.font,
                    boxed: frame.is_boxed(),
                    frame,
                    radius: d.text_radius,
                    fill: d.fill_style,
                    text_color: d.text_color,
                    border_color: d.border_color,
                    border_width: d.border_width,
                    border_style: d.border_style,
                    dash_scale: d.dash_scale,
                }));
                self.drag = Drag::Draw { start: p, alt };
            }
            Tool::Number => {
                d.selected = None;
                let n = d.next_number();
                d.draft = Some(d.new_item(Kind::Number {
                    at: p,
                    n,
                    seq: d.step_seq,
                    custom_text: None,
                    shape: d.step_shape,
                    radius: d.step_radius,
                    fill: d.fill_style,
                    text_color: d.text_color,
                    border_color: d.border_color,
                    border_width: d.border_width,
                    border_style: d.border_style,
                    dash_scale: d.dash_scale,
                    arrow: None,
                    label: String::new(),
                    label_ext: (0.0, 0.0),
                }));
                self.drag = Drag::Draw { start: p, alt };
            }
            Tool::Cursor => {
                d.selected = None;
                d.draft = Some(d.new_item(Kind::Cursor { at: p, style: d.cursor_style }));
                self.drag = Drag::Draw { start: p, alt };
            }
            Tool::Picker => self.drag = Drag::Pick,
            Tool::FormatPainter => self.drag = Drag::Idle,
            Tool::Crop => {
                d.crop_draft = Some(FRect::from_pts(p, p));
                self.drag = Drag::Crop { start: p };
            }
            Tool::Arrow | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Pencil | Tool::Marker | Tool::Censor | Tool::Spotlight => {
                d.selected = None;
                let kind = match d.tool {
                    Tool::Arrow => Kind::Arrow {
                        a: p,
                        b: p,
                        head: d.arrow_head,
                        head_shape: d.arrow_shape,
                        arrow_scale: d.arrow_scale,
                        style: d.stroke_style,
                        dash_scale: d.dash_scale,
                        text: String::new(),
                        text_size: d.arrow_text_size,
                        text_color: d.text_color,
                        font: d.font,
                        align: d.arrow_text_align,
                    },
                    Tool::Line => Kind::Line { a: p, b: p, nodes: Vec::new(), curve: d.curve_mode, head: d.line_head, head_shape: d.line_shape, arrow_scale: d.arrow_scale, style: d.stroke_style, dash_scale: d.dash_scale },
                    Tool::Rect => Kind::Rect { r: FRect::from_pts(p, p), shape: d.shape_kind, sides: d.active_rect_sides(), radius: d.rect_radius, style: d.stroke_style, dash_scale: d.dash_scale, fill: d.rect_fill },
                    Tool::Ellipse => Kind::Ellipse { r: FRect::from_pts(p, p), style: d.stroke_style },
                    Tool::Pencil => Kind::Pencil { pts: vec![p], smooth: d.pen_smooth, style: d.stroke_style, head: d.pen_head, head_shape: d.pen_shape, arrow_scale: d.arrow_scale, dash_scale: d.dash_scale },
                    Tool::Marker => Kind::Marker(vec![p]),
                    Tool::Censor => Kind::Censor { r: FRect::from_pts(p, p), mode: d.censor, radius: d.censor_radius },
                    _ => Kind::Spotlight(FRect::from_pts(p, p)),
                };
                d.draft = Some(d.new_item(kind));
                self.drag = Drag::Draw { start: p, alt };
            }
        }
    }

    pub fn moved(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        let unit = d.unit;
        match self.drag.clone() {
            Drag::Idle | Drag::Pick | Drag::CommitOnRelease => {}
            Drag::Draw { start, .. } => {
                let p = clamp_into(p, &d.sel);
                let raw = if shift { constrain_line(start, p) } else { p };
                let snapped_pt = if matches!(d.draft.as_ref().map(|i| &i.kind), Some(Kind::Arrow { .. } | Kind::Line { .. })) {
                    d.snap_line_endpoint(raw, None)
                } else {
                    None
                };
                let Some(draft) = d.draft.as_mut() else { return };
                let boxed = |p: PtF| FRect::from_pts(start, if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p });
                match &mut draft.kind {
                    Kind::Arrow { b, .. } | Kind::Line { b, .. } => {
                        self.snap_indicator = snapped_pt;
                        *b = snapped_pt.unwrap_or(raw);
                    }
                    Kind::Rect { r, .. } | Kind::Ellipse { r, .. } | Kind::Spotlight(r) => *r = boxed(p),
                    Kind::Censor { r, .. } => *r = boxed(p),
                    Kind::Pencil { pts: v, .. } => {
                        if shift {
                            *v = vec![start, constrain_line(start, p)];
                        } else if v.last().is_none_or(|l| dist(*l, p) >= unit) {
                            v.push(p);
                        }
                    }
                    Kind::Marker(v) => {
                        if shift {
                            *v = vec![start, constrain_hv(start, p)];
                        } else if v.last().is_none_or(|l| dist(*l, p) >= unit) {
                            v.push(p);
                        }
                    }
                    Kind::Number { at, arrow, .. } => {
                        let target = if shift { constrain_line(start, p) } else { p };
                        *arrow = if dist(*at, target) >= draft.width + CLICK_PX * unit { Some(target) } else { None };
                    }
                    Kind::Text { at, box_width, box_height, tail, boxed, frame, .. } => {
                        if (*boxed || frame.is_boxed()) && dist(start, p) >= 24.0 * unit {
                            let r = FRect::from_pts(start, p);
                            let pad_x = (draft.width * 0.45).max(8.0);
                            let pad_y = (draft.width * 0.30).max(5.0);
                            *at = (r.l + pad_x, r.t + pad_y);
                            *box_width = Some((r.width() - pad_x * 2.0).max(24.0));
                            *box_height = Some((r.height() - pad_y * 2.0).max(24.0));
                            *tail = None;
                        } else {
                            *at = start;
                            *box_width = None;
                            *box_height = None;
                            let target = if shift { constrain_line(start, p) } else { p };
                            *tail = if dist(*at, target) >= CLICK_PX * unit * 2.0 { Some(target) } else { None };
                        }
                    }
                    Kind::Cursor { at, .. } => {
                        *at = p;
                    }
                }
            }
            Drag::Crop { start } => {
                let p = clamp_into(p, &d.sel);
                d.crop_draft = Some(FRect::from_pts(start, if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p }));
            }
            Drag::MoveItem { id, from, orig, pushed, was_text_tool, .. } => {
                let delta = (p.0 - from.0, p.1 - from.1);
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::MoveItem { id, from, orig: orig.clone(), pushed: true, was_selected: false, was_text_tool };
                }
                d.replace_item(id, orig.moved(delta));
            }
            Drag::GripItem { id, grip, orig, pushed } => {
                let p = clamp_into(p, &d.sel);
                if !pushed {
                    let gpos = orig.grips().into_iter().find(|(g, _)| *g == grip).map(|(_, q)| q).unwrap_or(p);
                    if dist(p, gpos) < CLICK_PX * unit {
                        return;
                    }
                    d.push_undo();
                    self.drag = Drag::GripItem { id, grip, orig: orig.clone(), pushed: true };
                }
                let p = if matches!(grip, Grip::Start | Grip::End) && matches!(orig.kind, Kind::Line { .. } | Kind::Arrow { .. }) {
                    let snapped = d.snap_line_endpoint(p, Some(id));
                    self.snap_indicator = snapped;
                    snapped.unwrap_or(p)
                } else {
                    self.snap_indicator = None;
                    p
                };
                d.replace_item(id, orig.with_grip(grip, p, shift));
            }
            Drag::ResizeSel { h, orig, pushed } => {
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::ResizeSel { h, orig, pushed: true };
                }
                let r = resize_rect(FRect::of(orig), h, p, shift);
                d.set_sel(r);
            }
            Drag::MoveSel { from, orig, pushed, can_commit } => {
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::MoveSel { from, orig, pushed: true, can_commit };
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
        let unit = d.unit;
        let drag = std::mem::replace(&mut self.drag, Drag::Idle);
        self.snap_indicator = None;
        match drag {
            Drag::Idle => Done::Nothing,
            Drag::Pick => Done::Pick(p),
            Drag::CommitOnRelease => Done::Commit,
            Drag::Draw { start, alt } => {
                let Some(item) = d.draft.take() else { return Done::Nothing };
                let is_short_click = dist(p, start) < CLICK_PX * unit;
                if !alt
                    && is_short_click
                    && matches!(item.kind, Kind::Text { .. } | Kind::Number { .. })
                    && let Some(id) = d.top_hit(p)
                    && let Some(orig) = d.item(id).cloned()
                {
                    d.selected = Some(id);
                    d.select_item_tool(&orig);
                    return Done::Nothing;
                }
                if let Kind::Text { at, box_width, box_height, tail, .. } = item.kind {
                    let id = d.begin_text_with_box(at, box_width, box_height, tail);
                    self.last_click_placed = Some((std::time::Instant::now(), p, id));
                    return Done::Changed;
                }
                if big_enough(&item, unit) {
                    let is_click_place = matches!(item.kind, Kind::Number { .. } | Kind::Cursor { .. }) && dist(p, start) < CLICK_PX * unit;
                    let id = d.add(item);
                    d.selected = Some(id);
                    self.last_click_placed = is_click_place.then_some((std::time::Instant::now(), p, id));
                    Done::Changed
                } else if let Some(id) = d.top_hit(p)
                    && let Some(orig) = d.item(id).cloned()
                {
                    // Short left-click on an object selects it and reveals its handles + center Move button.
                    d.selected = Some(id);
                    d.select_item_tool(&orig);
                    Done::Nothing
                } else {
                    d.selected = None;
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
            Drag::MoveItem { id, pushed, was_selected, was_text_tool, .. } => {
                // a click on a text or arrow that was already selected (or clicked with Text tool) enters editing
                if !pushed
                    && ((was_selected && matches!(d.item(id).map(|i| &i.kind), Some(Kind::Text { .. } | Kind::Arrow { .. })))
                        || (was_text_tool && matches!(d.item(id).map(|i| &i.kind), Some(Kind::Text { .. }))))
                {
                    d.edit_text(id);
                }
                if pushed { Done::Changed } else { Done::Nothing }
            }
            Drag::GripItem { pushed, .. } | Drag::ResizeSel { pushed, .. } => {
                if pushed { Done::Changed } else { Done::Nothing }
            }
            Drag::MoveSel { pushed, can_commit, .. } => {
                if pushed {
                    Done::Changed
                } else if can_commit {
                    Done::Commit
                } else {
                    Done::Nothing
                }
            }
        }
    }

    /// Right-click selects the object under `p` and starts dragging it (returns `true` if an object was hit).
    pub fn right_press(&mut self, d: &mut Doc, p: PtF) -> bool {
        if d.editing.is_some() {
            d.finish_edit();
        }
        let p = clamp_into(p, &d.sel);
        if let Some(id) = d.top_hit(p)
            && let Some(orig) = d.item(id).cloned()
        {
            let was_selected = d.selected == Some(id);
            d.selected = Some(id);
            d.select_item_tool(&orig);
            self.drag = Drag::MoveItem { id, from: p, orig, pushed: false, was_selected, was_text_tool: false };
            return true;
        }
        false
    }

    /// The button was let go somewhere that is not ours, or Escape came: whatever was being shaped is dropped.
    pub fn abort(&mut self, d: &mut Doc) {
        d.draft = None;
        d.crop_draft = None;
        self.snap_indicator = None;
        self.drag = Drag::Idle;
    }
}

/// A shape that is not just a click.
fn big_enough(it: &Item, unit: f32) -> bool {
    let min = CLICK_PX * unit;
    match &it.kind {
        Kind::Arrow { a, b, .. } | Kind::Line { a, b, .. } => dist(*a, *b) >= min,
        Kind::Rect { r, .. } | Kind::Ellipse { r, .. } | Kind::Spotlight(r) | Kind::Censor { r, .. } => r.width() >= min && r.height() >= min,
        Kind::Pencil { pts: v, .. } | Kind::Marker(v) => v.len() >= 2,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::{ArrowEnds, Color, STROKES, StrokeStyle};

    fn doc() -> Doc {
        Doc::new(Rect::new(100, 100, 500, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0))
    }

    fn drag(g: &mut Gesture, d: &mut Doc, from: PtF, to: PtF, shift: bool) -> Done {
        g.press(d, from, shift);
        g.moved(d, ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), shift);
        g.released(d, to, shift)
    }

    #[test]
    fn a_dragged_rectangle_becomes_one_item_and_one_undo_step() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Rect;
        assert_eq!(drag(&mut g, &mut d, (150., 150.), (300., 250.), false), Done::Changed);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].kind, Kind::Rect { r: FRect { l: 150., t: 150., r: 300., b: 250. }, shape: crate::annot::model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None });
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
        let Kind::Ellipse { r, .. } = d.items[0].kind else { panic!() };
        assert_eq!((r.width(), r.height()), (110., 110.));
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 300.), (300., 310.), true);
        let Kind::Line { b, .. } = d.items[1].kind else { panic!() };
        assert!((b.1 - 300.).abs() < 1e-3, "horizontal: {b:?}");
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (450., 350.), (900., 900.), false);
        let Kind::Rect { r, .. } = d.items[2].kind else { panic!() };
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
        let Kind::Pencil { pts: v, .. } = &d.items[0].kind else { panic!() };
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
        assert_eq!(d.items[0].kind, Kind::Rect { r: FRect { l: 180., t: 180., r: 330., b: 280. }, shape: crate::annot::model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None });
        assert_eq!(d.undo_depth(), 2);
        // its outer SE handle resizes its outer stroke boundary to (400, 350) -> centerline (398, 348) for width 4
        assert_eq!(drag(&mut g, &mut d, (332., 282.), (400., 350.), false), Done::Changed);
        assert_eq!(d.items[0].kind, Kind::Rect { r: FRect { l: 180., t: 180., r: 398., b: 348. }, shape: crate::annot::model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None });
        d.undo();
        assert_eq!(d.items[0].kind, Kind::Rect { r: FRect { l: 180., t: 180., r: 330., b: 280. }, shape: crate::annot::model::ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None });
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
        let id = d.editing.expect("typing");
        d.type_text("hello");
        // a click elsewhere ends it and starts another
        g.press(&mut d, (400., 350.), false);
        g.released(&mut d, (400., 350.), false);
        assert_ne!(d.editing, Some(id));
        d.finish_edit();
        assert_eq!(d.items.len(), 1, "the empty one is gone");
        // clicking the text in Select mode (press + release without drag) selects then edits it
        d.tool = Tool::Select;
        g.press(&mut d, (205., 205.), false);
        g.released(&mut d, (205., 205.), false);
        assert_eq!(d.selected, Some(id));
        g.press(&mut d, (205., 205.), false);
        g.released(&mut d, (205., 205.), false);
        assert_eq!(d.editing, Some(id));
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
        assert!(matches!(d.items[1].kind, Kind::Number { at: (200., 250.), n: 2, arrow: None, .. }));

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
    fn a_grip_drags_one_end_of_an_arrow() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        drag(&mut g, &mut d, (150., 150.), (300., 150.), false);
        d.tool = Tool::Select;
        g.press(&mut d, (225., 150.), false);
        g.released(&mut d, (225., 150.), false);
        assert_eq!(drag(&mut g, &mut d, (300., 150.), (300., 250.), false), Done::Changed);
        assert!(matches!(d.items[0].kind, Kind::Arrow { a: (150., 150.), b: (300., 250.), head: ArrowEnds::Both, style: StrokeStyle::Solid, .. }));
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
        assert_eq!(d.editing, None);

        // second click on already-selected Number marker does NOT enter text edit mode (Batch 11)
        g.press(&mut d, (200., 200.), false);
        assert_eq!(g.released(&mut d, (200., 200.), false), Done::Nothing);
        assert_eq!(d.editing, None);
        assert_eq!(d.selected, Some(id));
    }

    #[test]
    fn select_click_inside_empty_region_commits_copy_and_save_while_drag_moves_and_deselects_first() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Select;

        // Clean single click inside empty region -> Commit
        g.press(&mut d, (250., 250.), false);
        assert_eq!(g.released(&mut d, (252., 251.), false), Done::Commit);

        // Click outside region -> Nothing
        g.press(&mut d, (50., 50.), false);
        assert_eq!(g.released(&mut d, (50., 50.), false), Done::Nothing);

        // Drag inside empty region -> moves region, returns Changed (not Commit)
        assert_eq!(drag(&mut g, &mut d, (250., 250.), (270., 260.), false), Done::Changed);
        assert_eq!(d.sel, Rect::new(120, 110, 520, 410));

        // Draw an item, select it, then click empty region: first click only deselects
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (150., 150.), (220., 210.), false);
        let id = d.items[0].id;
        d.tool = Tool::Select;
        g.press(&mut d, (150., 180.), false);
        assert_eq!(g.released(&mut d, (150., 180.), false), Done::Nothing);
        assert_eq!(d.selected, Some(id));
        // Select mode keeps Tool::Select active so repeated drags continue moving the selected item.
        assert_eq!(d.tool, Tool::Select);

        // back in Select tool, clicking empty region first deselects (no commit yet)
        d.tool = Tool::Select;
        g.press(&mut d, (400., 300.), false);
        assert_eq!(g.released(&mut d, (400., 300.), false), Done::Nothing);
        assert_eq!(d.selected, None);

        // Next click on empty space with nothing selected -> Commit
        g.press(&mut d, (400., 300.), false);
        assert_eq!(g.released(&mut d, (400., 300.), false), Done::Commit);

        // While editing text, clicking empty space only finishes editing (does not commit)
        d.tool = Tool::Text;
        g.press(&mut d, (300., 200.), false);
        g.released(&mut d, (300., 200.), false);
        d.type_text("hi");
        assert!(d.editing.is_some());
        d.tool = Tool::Select;
        g.press(&mut d, (420., 320.), false);
        assert_eq!(g.released(&mut d, (420., 320.), false), Done::Nothing);
        assert!(d.editing.is_none());
    }

    #[test]
    fn text_tool_click_creates_plain_text_and_drag_creates_callout_with_tail() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Text;

        // Single click creates plain text with no tail
        g.press(&mut d, (180., 180.), false);
        assert_eq!(g.released(&mut d, (180., 180.), false), Done::Changed);
        let id1 = d.editing.expect("typing started");
        assert!(matches!(d.item(id1).unwrap().kind, Kind::Text { tail: None, .. }));
        d.type_text("Plain");
        d.finish_edit();

        // Drag creates text callout with triangle tail
        assert_eq!(drag(&mut g, &mut d, (200., 240.), (320., 280.), false), Done::Changed);
        let id2 = d.editing.expect("callout typing started");
        assert!(matches!(d.item(id2).unwrap().kind, Kind::Text { tail: Some((320., 280.)), .. }));
    }

    #[test]
    fn any_drawing_tool_picks_existing_object_and_auto_switches_tool() {
        let (mut d, mut g) = (doc(), Gesture::default());
        d.tool = Tool::Arrow;
        drag(&mut g, &mut d, (150., 150.), (300., 150.), false);
        let arrow_id = d.items[0].id;
        d.tool = Tool::Censor;
        drag(&mut g, &mut d, (160., 220.), (260., 300.), false);
        let censor_id = d.items[1].id;

        // Still in Censor tool: LEFT-click over Arrow always creates a NEW Censor (no stolen pick!), while RIGHT-click selects & drags it.
        g.press(&mut d, (220., 150.), false);
        g.moved(&mut d, (260., 190.), false);
        assert_eq!(g.released(&mut d, (260., 190.), false), Done::Changed);
        assert_eq!(d.items.len(), 3);
        // Right-click an uncovered point of the Arrow (290, 150) to select it and switch tool to Arrow.
        assert!(g.right_press(&mut d, (290., 150.)));
        assert_eq!(d.selected, Some(arrow_id));
        assert_eq!(d.tool, Tool::Arrow);
        g.abort(&mut d);

        // From Number tool: short non-Alt click over a Censor selects it; Alt+Click stacks a new Number directly on top of blur.
        d.selected = None;
        d.tool = Tool::Number;
        g.press(&mut d, (200., 260.), false);
        assert_eq!(g.released(&mut d, (200., 260.), false), Done::Nothing);
        assert_eq!(d.selected, Some(censor_id));
        d.selected = None;
        d.tool = Tool::Number;
        g.press_with_alt(&mut d, (200., 260.), false, true);
        assert_eq!(g.released(&mut d, (200., 260.), false), Done::Changed);
        assert!(matches!(d.items.last().unwrap().kind, Kind::Number { .. }));

        // From Select tool: clicking the Censor picks it (keeping Select active) so its mode can be changed.
        d.tool = Tool::Select;
        g.press(&mut d, (170., 230.), false);
        assert_eq!(g.released(&mut d, (170., 230.), false), Done::Nothing);
        assert_eq!(d.selected, Some(censor_id));
        assert_eq!(d.tool, Tool::Select);
        d.set_censor_mode(crate::annot::model::CensorMode::Blur);
        assert!(matches!(d.item(censor_id).unwrap().kind, Kind::Censor { mode: crate::annot::model::CensorMode::Blur, .. }));

        // Alt+Click stacks a new object directly over any existing object (even another Arrow)
        d.tool = Tool::Arrow;
        d.selected = None;
        g.press_with_alt(&mut d, (220., 150.), false, true);
        g.moved(&mut d, (220., 250.), false);
        assert_eq!(g.released(&mut d, (220., 250.), false), Done::Changed);
        assert_eq!(d.items.len(), 5);
    }

    #[test]
    fn short_left_click_selects_object_and_center_move_handle_drags_it() {
        let mut d = doc();
        let mut g = Gesture::default();
        d.tool = Tool::Rect;
        assert_eq!(drag(&mut g, &mut d, (140., 140.), (260., 220.), false), Done::Changed);
        let id = d.items[0].id;
        // Deselect, stay in Rect tool, then do a short left-click on the rect border.
        d.selected = None;
        g.press(&mut d, (140., 180.), false);
        assert_eq!(g.released(&mut d, (140., 180.), false), Done::Nothing);
        assert_eq!(d.selected, Some(id), "short left-click must select the object and reveal handles");

        // Grabbing the center Move grip drags the object even while in a drawing tool.
        let center = d.item(id).unwrap().grips().into_iter().find(|(gr, _)| *gr == crate::annot::model::Grip::Move).unwrap().1;
        let before = d.item(id).unwrap().bounds();
        g.press(&mut d, center, false);
        g.moved(&mut d, (center.0 + 30., center.1 + 20.), false);
        assert_eq!(g.released(&mut d, (center.0 + 30., center.1 + 20.), false), Done::Changed);
        let after = d.item(id).unwrap().bounds();
        assert!((after.l - (before.l + 30.)).abs() < 1e-2 && (after.t - (before.t + 20.)).abs() < 1e-2);
    }

    #[test]
    fn batch11_same_tool_drag_post_create_selected_and_double_click_commit() {
        let mut d = doc();
        let mut g = Gesture::default();
        // Creating a Censor selects it immediately so wheel adjusts it right away.
        d.tool = Tool::Censor;
        assert_eq!(drag(&mut g, &mut d, (140., 140.), (260., 240.), false), Done::Changed);
        let cid = d.items[0].id;
        assert_eq!(d.selected, Some(cid));

        // Left-dragging on an existing Censor while in Censor tool moves it instead of stacking another Censor.
        let before = d.item(cid).unwrap().bounds();
        g.press(&mut d, (200., 190.), false);
        g.moved(&mut d, (230., 210.), false);
        assert_eq!(g.released(&mut d, (230., 210.), false), Done::Changed);
        assert_eq!(d.items.len(), 1, "same-tool drag moves instead of creating duplicate");
        let after = d.item(cid).unwrap().bounds();
        assert!((after.l - (before.l + 30.)).abs() < 1e-2);

        // Cross-tool drag (Number over Censor) still stacks a new item.
        d.tool = Tool::Number;
        g.press(&mut d, (220., 200.), false);
        g.moved(&mut d, (240., 210.), false);
        assert_eq!(g.released(&mut d, (240., 210.), false), Done::Changed);
        assert_eq!(d.items.len(), 2);

        // Double-click empty canvas in a drag tool commits immediately.
        d.tool = Tool::Rect;
        g.press_with_opts(&mut d, (400., 350.), false, false, 2);
        assert_eq!(g.released(&mut d, (400., 350.), false), Done::Commit);

        // Double-click in Number tool undoes accidental Click-1 badge and commits.
        d.tool = Tool::Number;
        g.press_with_opts(&mut d, (380., 300.), false, false, 1);
        assert_eq!(g.released(&mut d, (380., 300.), false), Done::Changed);
        assert_eq!(d.items.len(), 3);
        g.press_with_opts(&mut d, (380., 300.), false, false, 2);
        assert_eq!(g.released(&mut d, (380., 300.), false), Done::Commit);
        assert_eq!(d.items.len(), 2, "accidental Click-1 badge removed before commit");

        // Short click with Text/Number over a different-tool item selects it; click-drag creates new.
        d.tool = Tool::Rect;
        assert_eq!(drag(&mut g, &mut d, (120., 280.), (200., 360.), false), Done::Changed);
        let rid = d.items.last().unwrap().id;
        let count_before = d.items.len();

        d.selected = None;
        d.tool = Tool::Text;
        g.press(&mut d, (120., 320.), false);
        assert_eq!(g.released(&mut d, (120., 320.), false), Done::Nothing);
        assert_eq!(d.selected, Some(rid), "short click in Text selects hovered Rect border");
        assert_eq!(d.items.len(), count_before);

        d.selected = None;
        d.tool = Tool::Number;
        g.press(&mut d, (120., 320.), false);
        assert_eq!(g.released(&mut d, (120., 320.), false), Done::Nothing);
        assert_eq!(d.selected, Some(rid), "short click in Number selects hovered Rect border");
        assert_eq!(d.items.len(), count_before);

        d.selected = None;
        d.tool = Tool::Number;
        g.press(&mut d, (120., 320.), false);
        g.moved(&mut d, (190., 340.), false);
        assert_eq!(g.released(&mut d, (190., 340.), false), Done::Changed);
        assert_eq!(d.items.len(), count_before + 1, "drag in Number over Rect border creates new badge");

        // Marker with Shift snaps strictly horizontal/vertical.
        d.tool = Tool::Marker;
        g.press(&mut d, (150., 150.), false);
        g.moved(&mut d, (250., 170.), true);
        assert_eq!(g.released(&mut d, (250., 170.), true), Done::Changed);
        if let Kind::Marker(pts) = &d.items.last().unwrap().kind {
            assert_eq!(pts.len(), 2);
            assert!((pts[0].1 - pts[1].1).abs() < 1e-3, "marker snapped horizontally");
        } else {
            panic!("expected Marker");
        }
    }
}
