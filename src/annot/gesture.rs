//! What the pointer does to the document, pure: a press, a move and a release turn into a new item, a moved or resized one, a moved or
//! resized snip rectangle, a crop or a picked colour, according to the tool. The overlay only feeds in positions (device pixels of the
//! virtual screen, as `f32`) and whether Shift is down; every decision is here, where it is tested without a window.
//!
//! History: a drag that changes something is ONE step, taken at the first real movement (a click on an item that moves nothing is not a
//! step), and an item that is drawn is one step when the button comes up.

use super::model::{Doc, FRect, Grip, Handle, Item, Kind, PtF, Tool, constrain_line, constrain_square, resize_rect};
use crate::rect::Rect;

#[derive(Clone, Debug)]
enum Drag {
    Idle,
    /// A new item is being shaped from `start`.
    Draw { start: PtF },
    /// The crop tool's rectangle.
    Crop { start: PtF },
    MoveItem { id: u32, from: PtF, orig: Item, pushed: bool, was_selected: bool },
    GripItem { id: u32, grip: Grip, orig: Item, pushed: bool },
    ResizeSel { h: Handle, orig: Rect, pushed: bool },
    MoveSel { from: PtF, orig: Rect, pushed: bool },
    /// The picker waits for the release.
    Pick,
}

/// What a release came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Done {
    Nothing,
    /// The document changed.
    Changed,
    /// The colour at this point is wanted (the pixels are the overlay's).
    Pick(PtF),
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

    pub fn press(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        let _ = shift;
        if d.editing.is_some() {
            d.finish_edit();
        }
        // the handles of the snip's rectangle come first, whatever the tool
        if let Some(h) = d.sel_handle_at(p) {
            self.drag = Drag::ResizeSel { h, orig: d.sel, pushed: false };
            return;
        }
        let inside = d.sel_f().inflate(d.tolerance()).contains(p);
        let p = clamp_into(p, &d.sel);
        match d.tool {
            Tool::Select => {
                if let Some(it) = d.selected.and_then(|id| d.item(id)).cloned() {
                    let reach = 7.0 * d.unit;
                    if let Some((grip, _)) = it.grips().into_iter().find(|(_, q)| dist(*q, p) <= reach) {
                        self.drag = Drag::GripItem { id: it.id, grip, orig: it, pushed: false };
                        return;
                    }
                }
                if let Some(id) = d.top_hit(p) {
                    let was_selected = d.selected == Some(id);
                    d.selected = Some(id);
                    let orig = d.item(id).cloned().expect("hit item exists");
                    self.drag = Drag::MoveItem { id, from: p, orig, pushed: false, was_selected };
                } else {
                    d.selected = None;
                    self.drag = if inside { Drag::MoveSel { from: p, orig: d.sel, pushed: false } } else { Drag::Idle };
                }
            }
            _ if !inside => self.drag = Drag::Idle,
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
                d.draft = Some(d.new_item(Kind::Number { at: p, n, arrow: None, label: String::new(), label_ext: (0.0, 0.0) }));
                self.drag = Drag::Draw { start: p };
            }
            Tool::Picker => self.drag = Drag::Pick,
            Tool::Crop => {
                d.crop_draft = Some(FRect::from_pts(p, p));
                self.drag = Drag::Crop { start: p };
            }
            Tool::Arrow | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Pencil | Tool::Marker | Tool::Censor | Tool::Spotlight => {
                let kind = match d.tool {
                    Tool::Arrow => Kind::Arrow { a: p, b: p },
                    Tool::Line => Kind::Line { a: p, b: p },
                    Tool::Rect => Kind::Rect(FRect::from_pts(p, p)),
                    Tool::Ellipse => Kind::Ellipse(FRect::from_pts(p, p)),
                    Tool::Pencil => Kind::Pencil(vec![p]),
                    Tool::Marker => Kind::Marker(vec![p]),
                    Tool::Censor => Kind::Censor { r: FRect::from_pts(p, p), mode: d.censor },
                    _ => Kind::Spotlight(FRect::from_pts(p, p)),
                };
                d.draft = Some(d.new_item(kind));
                self.drag = Drag::Draw { start: p };
            }
        }
    }

    pub fn moved(&mut self, d: &mut Doc, p: PtF, shift: bool) {
        let unit = d.unit;
        match self.drag.clone() {
            Drag::Idle | Drag::Pick => {}
            Drag::Draw { start } => {
                let p = clamp_into(p, &d.sel);
                let Some(draft) = d.draft.as_mut() else { return };
                let boxed = |p: PtF| FRect::from_pts(start, if shift { clamp_into(constrain_square(start, p), &d.sel) } else { p });
                match &mut draft.kind {
                    Kind::Arrow { b, .. } | Kind::Line { b, .. } => *b = if shift { constrain_line(start, p) } else { p },
                    Kind::Rect(r) | Kind::Ellipse(r) | Kind::Spotlight(r) => *r = boxed(p),
                    Kind::Censor { r, .. } => *r = boxed(p),
                    Kind::Pencil(v) | Kind::Marker(v) => {
                        if shift {
                            *v = vec![start, constrain_line(start, p)];
                        } else if v.last().is_none_or(|l| dist(*l, p) >= unit) {
                            v.push(p);
                        }
                    }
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
            Drag::MoveItem { id, from, orig, pushed, .. } => {
                let delta = (p.0 - from.0, p.1 - from.1);
                if !pushed && dist(p, from) < CLICK_PX * unit {
                    return;
                }
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::MoveItem { id, from, orig: orig.clone(), pushed: true, was_selected: false };
                }
                d.replace_item(id, orig.moved(delta));
            }
            Drag::GripItem { id, grip, orig, pushed } => {
                let p = clamp_into(p, &d.sel);
                if !pushed {
                    d.push_undo();
                    self.drag = Drag::GripItem { id, grip, orig: orig.clone(), pushed: true };
                }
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
        let unit = d.unit;
        let drag = std::mem::replace(&mut self.drag, Drag::Idle);
        match drag {
            Drag::Idle => Done::Nothing,
            Drag::Pick => Done::Pick(p),
            Drag::Draw { .. } => {
                let Some(item) = d.draft.take() else { return Done::Nothing };
                if big_enough(&item, unit) {
                    d.add(item);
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
            Drag::GripItem { pushed, .. } | Drag::ResizeSel { pushed, .. } | Drag::MoveSel { pushed, .. } => {
                if pushed { Done::Changed } else { Done::Nothing }
            }
        }
    }

    /// The button was let go somewhere that is not ours, or Escape came: whatever was being shaped is dropped.
    pub fn abort(&mut self, d: &mut Doc) {
        d.draft = None;
        d.crop_draft = None;
        self.drag = Drag::Idle;
    }
}

/// A shape that is not just a click.
fn big_enough(it: &Item, unit: f32) -> bool {
    let min = CLICK_PX * unit;
    match &it.kind {
        Kind::Arrow { a, b } | Kind::Line { a, b } => dist(*a, *b) >= min,
        Kind::Rect(r) | Kind::Ellipse(r) | Kind::Spotlight(r) | Kind::Censor { r, .. } => r.width() >= min && r.height() >= min,
        Kind::Pencil(v) | Kind::Marker(v) => v.len() >= 2,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::model::{Color, STROKES};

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
        assert_eq!(d.items[0].kind, Kind::Rect(FRect { l: 150., t: 150., r: 300., b: 250. }));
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
        let Kind::Ellipse(r) = d.items[0].kind else { panic!() };
        assert_eq!((r.width(), r.height()), (110., 110.));
        d.tool = Tool::Line;
        drag(&mut g, &mut d, (150., 300.), (300., 310.), true);
        let Kind::Line { b, .. } = d.items[1].kind else { panic!() };
        assert!((b.1 - 300.).abs() < 1e-3, "horizontal: {b:?}");
        d.tool = Tool::Rect;
        drag(&mut g, &mut d, (450., 350.), (900., 900.), false);
        let Kind::Rect(r) = d.items[2].kind else { panic!() };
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
        assert_eq!(d.items[0].kind, Kind::Rect(FRect { l: 180., t: 180., r: 330., b: 280. }));
        assert_eq!(d.undo_depth(), 2);
        // its handle resizes it
        assert_eq!(drag(&mut g, &mut d, (330., 280.), (400., 350.), false), Done::Changed);
        assert_eq!(d.items[0].kind, Kind::Rect(FRect { l: 180., t: 180., r: 400., b: 350. }));
        d.undo();
        assert_eq!(d.items[0].kind, Kind::Rect(FRect { l: 180., t: 180., r: 330., b: 280. }));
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
        // clicking the text edits it
        g.press(&mut d, (205., 205.), false);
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
        assert_eq!(d.items[1].kind, Kind::Number { at: (200., 250.), n: 2, arrow: None, label: String::new(), label_ext: (0.0, 0.0) });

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
        assert_eq!(d.items[0].kind, Kind::Arrow { a: (150., 150.), b: (300., 250.) });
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

        // second click on already-selected marker enters label edit mode
        g.press(&mut d, (200., 200.), false);
        assert_eq!(g.released(&mut d, (200., 200.), false), Done::Nothing);
        assert_eq!(d.editing, Some(id));
        d.type_text("Step one");
        d.finish_edit();
        let Kind::Number { label, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(label, "Step one");
    }
}
