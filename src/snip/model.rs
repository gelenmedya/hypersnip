//! What the snip overlay does with the pointer and the keys, pure: the three modes (Region / Window / Screen), the drag of the region
//! mode, which rectangle is shown undimmed and what a release or a click takes. The overlay windows only feed events in and draw what
//! [`Model::highlight`] says; every decision is here, where it is tested without a window.
//!
//! One model serves every monitor's window: positions are points of the virtual screen (see `geom::to_screen`), so a drag that begins on
//! one monitor and ends on another is one drag.

use crate::rect::Rect;

use super::geom::{self, Monitor, Pt, Win};

/// What a click or a drag takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Bölge: a rectangle the user drags.
    #[default]
    Region,
    /// Window: the window under the pointer.
    Window,
    /// Screen: the monitor under the pointer.
    Screen,
}

/// What an event decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing is decided; the overlay stays.
    Pending,
    /// The overlay closes and nothing is copied (Escape, a right click, the close button).
    Cancel,
    /// The overlay closes and this rectangle of the virtual screen is copied.
    Take(Rect),
}

#[derive(Clone, Debug)]
pub struct Model {
    mode: Mode,
    monitors: Vec<Monitor>,
    /// Topmost first.
    windows: Vec<Win>,
    /// Child/UI sub-region rectangles paired with their owner window HWND (collected off-UI thread).
    sub_rects: Vec<(isize, Rect)>,
    limit: Rect,
    pointer: Option<Pt>,
    /// Where the button went down in the region mode.
    drag_from: Option<Pt>,
    /// In the region mode the window under the pointer is outlined, and a click without a drag takes it (Tab turns it off).
    snap: bool,
}

impl Model {
    pub fn new(monitors: Vec<Monitor>, windows: Vec<Win>) -> Model {
        let limit = geom::virtual_screen(&monitors);
        Model { mode: Mode::Region, monitors, windows, sub_rects: Vec::new(), limit, pointer: None, drag_from: None, snap: true }
    }

    pub fn set_sub_regions(&mut self, rects: Vec<(isize, Rect)>) {
        self.sub_rects = rects;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    pub fn limit(&self) -> Rect {
        self.limit
    }

    /// A mode was chosen on the toolbar. A drag in progress is dropped: its rectangle belonged to the other mode.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.drag_from = None;
    }

    pub fn pointer_moved(&mut self, p: Pt) {
        self.pointer = Some(p);
    }

    /// The left button went down at `p`.
    pub fn press(&mut self, p: Pt) {
        self.pointer = Some(p);
        if self.mode == Mode::Region {
            self.drag_from = Some(p);
        }
    }

    /// The left button came up at `p`: a finished drag, or a click.
    pub fn release(&mut self, p: Pt) -> Outcome {
        self.pointer = Some(p);
        match self.mode {
            Mode::Region => match self.drag_from.take() {
                // (a drag too short to be one is a click: it takes the window under it while snapping)
                Some(from) => geom::region_of_drag(from, p, &self.limit).or_else(|| self.snapped(p)).map_or(Outcome::Pending, Outcome::Take),
                None => Outcome::Pending,
            },
            Mode::Window => self.window_under(p).map_or(Outcome::Pending, Outcome::Take),
            Mode::Screen => self.screen_under(p).map_or(Outcome::Pending, Outcome::Take),
        }
    }

    /// Escape, a right click, the close button.
    pub fn cancel(&mut self) -> Outcome {
        self.drag_from = None;
        Outcome::Cancel
    }

    /// Whether a region is being dragged now.
    pub fn dragging(&self) -> bool {
        self.drag_from.is_some()
    }

    fn window_under(&self, p: Pt) -> Option<Rect> {
        let i = geom::window_at(p, &self.windows, &self.limit)?;
        geom::window_region(&self.windows[i], &self.limit)
    }

    fn screen_under(&self, p: Pt) -> Option<Rect> {
        geom::nearest_monitor(p, &self.monitors).map(|i| self.monitors[i].rect)
    }

    /// The rectangle that is drawn undimmed now (and whose size is printed): the dragged region, the window or the monitor under the
    /// pointer. `None` when there is none (the pointer has not moved yet, no window is under it, a drag that is still a click).
    pub fn highlight(&self) -> Option<Rect> {
        let p = self.pointer?;
        match self.mode {
            Mode::Region => match self.drag_from {
                Some(from) => geom::region_of_drag(from, p, &self.limit).or_else(|| self.snapped(p)),
                None => self.snapped(p),
            },
            Mode::Window => self.window_under(p),
            Mode::Screen => self.screen_under(p),
        }
    }

    /// The smallest sub-region (or window fallback) under `p` while the region mode snaps.
    fn snapped(&self, p: Pt) -> Option<Rect> {
        if !self.snap {
            return None;
        }
        let i = geom::window_at(p, &self.windows, &self.limit)?;
        let owner = self.windows[i].hwnd;
        let sub = self
            .sub_rects
            .iter()
            .filter(|(h, r)| *h == owner && r.contains(p.0, p.1))
            .map(|(_, r)| r.intersect(&self.limit))
            .filter(|r| !r.is_empty())
            .min_by_key(|r| i64::from(r.width()) * i64::from(r.height()));
        sub.or_else(|| geom::window_region(&self.windows[i], &self.limit))
    }

    #[cfg(test)]
    pub fn snap(&self) -> bool {
        self.snap
    }

    /// Tab. In the region mode: snapping to windows on or off. From the window mode, which always snaps: back to the region mode
    /// without snapping. From the whole-screen mode: to the region mode with snapping.
    pub fn toggle_snap(&mut self) {
        match self.mode {
            Mode::Region => self.snap = !self.snap,
            Mode::Window => {
                self.snap = false;
                self.set_mode(Mode::Region);
            }
            Mode::Screen => {
                self.snap = true;
                self.set_mode(Mode::Region);
            }
        }
        self.drag_from = None;
    }

    /// F: the monitor under the pointer is taken (the primary one while the pointer has not moved yet).
    pub fn full_screen(&mut self) -> Outcome {
        self.drag_from = None;
        let rect = match self.pointer {
            Some(p) => self.screen_under(p),
            None => self.monitors.first().map(|m| m.rect),
        };
        rect.map_or(Outcome::Pending, Outcome::Take)
    }

    /// The size printed next to the highlight, in pixels.
    #[cfg(test)]
    pub fn size_label(&self) -> Option<(i32, i32)> {
        self.highlight().map(|r| (r.width(), r.height()))
    }
}

/// Where the size label goes: its top-left in the virtual screen, for a label `label` pixels wide and high beside `target`. Below the
/// rectangle's left edge when it fits on the screen, else above, else inside the rectangle at its bottom-left (a rectangle that fills the
/// screen). Always kept on the screen.
pub fn label_place(target: Rect, label: (i32, i32), limit: &Rect) -> Pt {
    const GAP: i32 = 8;
    let (w, h) = label;
    let x = target.left.min(limit.right - w).max(limit.left);
    let below = target.bottom + GAP;
    let above = target.top - GAP - h;
    let y = if below + h <= limit.bottom {
        below
    } else if above >= limit.top {
        above
    } else {
        (target.bottom - GAP - h).max(limit.top)
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitors() -> Vec<Monitor> {
        vec![Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 }, Monitor { rect: Rect::new(-1440, -560, 0, 2000), scale: 1.5 }]
    }

    fn windows() -> Vec<Win> {
        vec![Win { hwnd: 11, rect: Rect::new(600, 300, 900, 500) }, Win { hwnd: 22, rect: Rect::new(100, 100, 1500, 900) }]
    }

    fn model() -> Model {
        Model::new(monitors(), windows())
    }

    #[test]
    fn the_region_mode_is_the_default() {
        assert_eq!(model().mode(), Mode::Region);
        assert_eq!(model().highlight(), None);
    }

    #[test]
    fn a_drag_shows_its_rectangle_while_it_goes_and_a_release_takes_it() {
        let mut m = model();
        m.pointer_moved((10, 10));
        assert_eq!(m.highlight(), None, "no button yet: only the cross");
        m.press((10, 10));
        assert!(m.dragging());
        assert_eq!(m.highlight(), None, "still a click");
        m.pointer_moved((50, 40));
        assert_eq!(m.highlight(), Some(Rect::new(10, 10, 50, 40)));
        assert_eq!(m.size_label(), Some((40, 30)));
        m.pointer_moved((110, 60));
        assert_eq!(m.release((110, 60)), Outcome::Take(Rect::new(10, 10, 110, 60)));
        assert!(!m.dragging());
    }

    #[test]
    fn without_snapping_a_click_without_a_drag_takes_nothing_and_the_overlay_stays() {
        let mut m = model();
        m.toggle_snap();
        assert!(!m.snap());
        m.press((300, 300));
        assert_eq!(m.release((301, 302)), Outcome::Pending);
        assert_eq!(m.highlight(), None);
        // and a new press starts a new drag
        m.press((310, 310));
        assert_eq!(m.release((410, 360)), Outcome::Take(Rect::new(310, 310, 410, 360)));
    }

    #[test]
    fn a_release_without_a_press_in_this_overlay_is_nothing() {
        // (the press went to the toolbar, say, and the button came up on the dimmed picture)
        let mut m = model();
        assert_eq!(m.release((100, 100)), Outcome::Pending);
    }

    #[test]
    fn a_drag_from_one_monitor_to_another_is_one_region_in_device_pixels() {
        let mut m = model();
        let a = geom::to_screen(&m.monitors()[1].clone(), (900.0, 300.0));
        let b = geom::to_screen(&m.monitors()[0].clone(), (400.0, 200.0));
        m.press(a);
        m.pointer_moved(b);
        assert_eq!(m.size_label(), Some((490, 310)));
        assert_eq!(m.release(b), Outcome::Take(Rect::new(-90, -110, 400, 200)));
    }

    #[test]
    fn a_drag_that_runs_off_the_screen_is_cut_to_it() {
        let mut m = model();
        m.press((1800, 900));
        assert_eq!(m.release((2500, 1500)), Outcome::Take(Rect::new(1800, 900, 1920, 1500)));
    }

    #[test]
    fn escape_and_the_right_click_cancel_also_in_the_middle_of_a_drag() {
        let mut m = model();
        m.press((10, 10));
        m.pointer_moved((200, 200));
        assert_eq!(m.cancel(), Outcome::Cancel);
        assert!(!m.dragging());
        assert_eq!(m.highlight(), Some(Rect::new(100, 100, 1500, 900)), "only the snapped window, the drag is gone");
    }

    #[test]
    fn the_window_mode_outlines_the_window_under_the_pointer_and_a_click_takes_it() {
        let mut m = model();
        m.set_mode(Mode::Window);
        m.pointer_moved((700, 400));
        assert_eq!(m.highlight(), Some(Rect::new(600, 300, 900, 500)), "the dialog is over the editor");
        m.pointer_moved((200, 200));
        assert_eq!(m.highlight(), Some(Rect::new(100, 100, 1500, 900)));
        m.press((200, 200));
        assert!(!m.dragging(), "no drag in the window mode");
        assert_eq!(m.release((200, 200)), Outcome::Take(Rect::new(100, 100, 1500, 900)));
        // over no window: nothing is outlined, a click takes nothing
        m.pointer_moved((1700, 1000));
        assert_eq!(m.highlight(), None);
        assert_eq!(m.release((1700, 1000)), Outcome::Pending);
    }

    #[test]
    fn the_whole_screen_mode_takes_the_monitor_under_the_pointer() {
        let mut m = model();
        m.set_mode(Mode::Screen);
        m.pointer_moved((-300, 100));
        assert_eq!(m.highlight(), Some(Rect::new(-1440, -560, 0, 2000)));
        assert_eq!(m.size_label(), Some((1440, 2560)));
        m.pointer_moved((1000, 500));
        assert_eq!(m.release((1000, 500)), Outcome::Take(Rect::new(0, 0, 1920, 1080)));
        // a point in the gap below the primary monitor belongs to the nearest one
        assert_eq!(m.release((500, 1500)), Outcome::Take(Rect::new(0, 0, 1920, 1080)));
    }

    #[test]
    fn changing_the_mode_drops_the_drag_that_was_going() {
        let mut m = model();
        m.press((10, 10));
        m.pointer_moved((300, 300));
        assert!(m.highlight().is_some());
        m.set_mode(Mode::Window);
        assert!(!m.dragging());
        m.set_mode(Mode::Region);
        m.toggle_snap(); // (the pointer is over a window, which snapping would outline)
        assert_eq!(m.highlight(), None);
        assert_eq!(m.release((300, 300)), Outcome::Pending);
    }

    #[test]
    fn the_size_label_goes_below_the_rectangle_else_above_else_inside() {
        let limit = Rect::new(0, 0, 1920, 1080);
        // room below
        assert_eq!(label_place(Rect::new(100, 100, 300, 200), (80, 24), &limit), (100, 208));
        // no room below, room above
        assert_eq!(label_place(Rect::new(100, 900, 300, 1070), (80, 24), &limit), (100, 868));
        // a rectangle that fills the screen: inside, at the bottom left
        assert_eq!(label_place(limit, (80, 24), &limit), (0, 1048));
        // a label near the right edge is pulled in
        assert_eq!(label_place(Rect::new(1900, 100, 1920, 200), (80, 24), &limit), (1840, 208));
        // on a monitor with a negative origin
        let neg = Rect::new(-1440, -560, 1920, 2000);
        assert_eq!(label_place(Rect::new(-1440, -560, -1240, -400), (80, 24), &neg), (-1440, -392));
    }

    #[test]
    fn snapping_is_on_by_default_the_region_mode_outlines_the_window_under_the_pointer_and_a_click_takes_it() {
        let mut m = model();
        assert!(m.snap());
        m.pointer_moved((700, 400));
        assert_eq!(m.highlight(), Some(Rect::new(600, 300, 900, 500)), "the dialog is over the editor");
        // a click that is not a drag takes the window
        m.press((700, 400));
        assert_eq!(m.highlight(), Some(Rect::new(600, 300, 900, 500)), "still the window while it is a click");
        assert_eq!(m.release((701, 401)), Outcome::Take(Rect::new(600, 300, 900, 500)));
        // a real drag takes its own rectangle, whatever windows are under it
        m.press((650, 350));
        m.pointer_moved((800, 450));
        assert_eq!(m.highlight(), Some(Rect::new(650, 350, 800, 450)));
        assert_eq!(m.release((800, 450)), Outcome::Take(Rect::new(650, 350, 800, 450)));
        // over no window: nothing is outlined and a click takes nothing
        m.pointer_moved((1700, 1000));
        assert_eq!(m.highlight(), None);
        m.press((1700, 1000));
        assert_eq!(m.release((1700, 1000)), Outcome::Pending);
    }

    #[test]
    fn tab_turns_snapping_off_and_on() {
        let mut m = model();
        m.pointer_moved((700, 400));
        m.toggle_snap();
        assert!(!m.snap());
        assert_eq!(m.mode(), Mode::Region);
        assert_eq!(m.highlight(), None, "no outline without snapping");
        m.toggle_snap();
        assert!(m.snap());
        assert!(m.highlight().is_some());
        // from the window mode: back to the plain region mode
        m.set_mode(Mode::Window);
        m.toggle_snap();
        assert_eq!((m.mode(), m.snap()), (Mode::Region, false));
        // from the whole-screen mode: to the region mode with snapping
        m.set_mode(Mode::Screen);
        m.toggle_snap();
        assert_eq!((m.mode(), m.snap()), (Mode::Region, true));
        // a drag that was going is dropped
        m.press((10, 10));
        m.toggle_snap();
        assert!(!m.dragging());
    }

    #[test]
    fn f_takes_the_monitor_under_the_pointer_or_the_primary_one() {
        let mut m = model();
        assert_eq!(m.full_screen(), Outcome::Take(Rect::new(0, 0, 1920, 1080)), "no pointer yet: the primary monitor");
        m.pointer_moved((-300, 100));
        assert_eq!(m.full_screen(), Outcome::Take(Rect::new(-1440, -560, 0, 2000)));
        // in any mode, and a drag in progress is not a reason to refuse
        m.set_mode(Mode::Window);
        m.pointer_moved((1000, 500));
        assert_eq!(m.full_screen(), Outcome::Take(Rect::new(0, 0, 1920, 1080)));
        assert_eq!(Model::new(Vec::new(), Vec::new()).full_screen(), Outcome::Pending, "no monitor, nothing to take");
    }

    #[test]
    fn region_mode_snaps_to_smallest_sub_region_while_window_mode_keeps_full_window() {
        let mut m = model();
        // Window 0 is hwnd 11, rect (600, 300, 900, 500) in `model()`.
        m.set_sub_regions(vec![
            (11, Rect::new(610, 310, 890, 490)),
            (11, Rect::new(620, 320, 740, 400)),
        ]);
        m.pointer_moved((650, 350));
        assert_eq!(m.highlight(), Some(Rect::new(620, 320, 740, 400)), "Region picks smallest sub-region");
        m.pointer_moved((820, 440));
        assert_eq!(m.highlight(), Some(Rect::new(610, 310, 890, 490)), "Region falls back to enclosing sub-region");
        m.set_mode(Mode::Window);
        m.pointer_moved((650, 350));
        assert_eq!(m.highlight(), Some(Rect::new(600, 300, 900, 500)), "Window keeps full window bounds");
    }
}
