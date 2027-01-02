//! Cutting pieces out of the picture and erasing: the part that needs the pixels. The items and what a drag does with them are the
//! model's (`crate::annot`, pure).
//!
//! A piece is taken from the picture AS IT STANDS (the captured screen with the items drawn on it), never from the captured screen
//! alone: a copy of a censored area must hold the censored pixels. The spotlights' dim is left out, the piece is dimmed where it is put.
//!
//! What a cut leaves and what the eraser paints is the colour that surrounds the place, so on a plain background it simply disappears.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;

use super::annotate::Annot;
use super::finish::Source;
use crate::annot::model::{self, Bitmap, Color, FRect, Item, Kind, PtF, Tool};
use crate::annot::raster;
use crate::annot::recolour::recolour;
use crate::rect::Rect;
use crate::snip::frame::{Frame, Part, crop_parts};
use crate::snip::keys::beat_during;

impl Annot {
    /// The picture inside `rect` as it stands.
    fn composite(&self, sources: &[Source], rect: Rect) -> Option<Frame> {
        self.composite_of(sources, rect, model::paint_order(&self.doc.items))
    }

    /// The picture inside `rect` with these items of the document on it, given in the order they are painted in.
    fn composite_of(&self, sources: &[Source], rect: Rect, items: Vec<&Item>) -> Option<Frame> {
        let parts: Vec<_> = sources.iter().map(Source::part).collect();
        let mut f = crop_parts(&parts, rect)?;
        let items: Vec<Item> = items.into_iter().filter(|i| !matches!(i.kind, Kind::Spotlight(_))).cloned().collect();
        raster::render_ordered(&mut f, (rect.left, rect.top), &items, &self.doc.links_in(&items)).then_some(f)
    }

    /// The pixels of the area `r` and the colour around it. The whole snip is put together and the piece cut from that: a censor
    /// averages over its whole rectangle, so a crop of the area alone would not hold what the user sees.
    fn take(&mut self, sources: &[Source], r: FRect) -> Option<(Arc<Bitmap>, Color)> {
        let sel = self.doc.sel;
        let rect = r.to_rect(&sel);
        let whole = self.composite(sources, sel)?;
        let o = FRect::of(rect).inflate(2.0);
        let across = (0..o.width() as i32).flat_map(|i| [(o.l + i as f32, o.t), (o.l + i as f32, o.b - 1.0)]);
        let down = (0..o.height() as i32).flat_map(|i| [(o.l, o.t + i as f32), (o.r - 1.0, o.t + i as f32)]);
        let around = common_colour(&whole, sel, across.chain(down))?;
        let part = Part { rect: sel, width: whole.width, height: whole.height, bgra: &whole.bgra, light: None };
        let f = crop_parts(&[part], rect)?;
        let bitmap = Bitmap::new(f.width, f.height, f.bgra);
        self.register(&bitmap)?;
        Some((bitmap, around))
    }

    /// What "Save to buffer" saves: the chosen area, else the selected piece's picture, else the whole snip. An area or a piece is
    /// cut from the composite, never taken from a piece's own bitmap: that one does not know what was drawn over it.
    pub fn for_buffer(&mut self, sources: &[Source]) -> Option<ToKeep> {
        self.doc.finish_edit();
        let sel = self.doc.sel;
        let piece = || self.doc.item(self.doc.selected?).filter(|i| matches!(i.kind, Kind::Piece { .. })).map(Item::picture_rect);
        let Some(r) = self.doc.area.or_else(piece) else {
            return Some(ToKeep::Whole { region: sel, items: self.doc.items.clone(), connect_steps: self.doc.connect_steps });
        };
        let whole = self.composite(sources, sel)?;
        let part = Part { rect: sel, width: whole.width, height: whole.height, bgra: &whole.bgra, light: None };
        crop_parts(&[part], r.to_rect(&sel)).map(ToKeep::Cut)
    }

    /// A picture of the buffer is laid in the middle of what is seen of the snip.
    pub fn insert(&mut self, f: Frame) {
        let bitmap = Bitmap::new(f.width, f.height, f.bgra);
        if self.register(&bitmap).is_none() {
            return;
        }
        let s = self.doc.sel_f();
        let middle = self.to_doc(((s.l + s.r) / 2.0, (s.t + s.b) / 2.0));
        self.gesture.abort(&mut self.doc);
        self.doc.insert(bitmap, middle);
        self.panel = None;
    }

    /// The overlay can only draw a bitmap it has a picture of.
    fn register(&mut self, bitmap: &Bitmap) -> Option<()> {
        let image = image::RgbaImage::from_raw(bitmap.w, bitmap.h, bitmap.bgra.clone())?;
        self.images.insert(bitmap.id, Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
        Some(())
    }

    /// The fill tool: the background at `from` takes the current colour, the connected area of it or with `within` all of it in
    /// that box. Returns whether anything changed (then one item was made).
    pub fn fill(&mut self, sources: &[Source], from: PtF, within: Option<FRect>) -> bool {
        let sel = self.doc.sel;
        self.doc.finish_edit();
        let seed = ((from.0.floor() as i32 - sel.left).clamp(0, sel.width() - 1), (from.1.floor() as i32 - sel.top).clamp(0, sel.height() - 1));
        let within = within.map(|r| Rect::new(r.l as i32 - sel.left, r.t as i32 - sel.top, r.r as i32 - sel.left, r.b as i32 - sel.top));
        // (a big picture may take seconds, and the keys must not go to the program underneath meanwhile)
        let made = beat_during(|| {
            // (without the drawings and glasses that go on top of the fill: they are not filled, and the page under them is)
            let (under, over) = model::split_for_fill(&self.doc.items, &self.doc.links());
            // (nor the glasses that stay below: the fill leaves their place free, see `clear_glasses`)
            let picture = under.iter().filter(|i| !matches!(i.kind, Kind::Lens { .. })).copied().collect();
            let f = self.composite_of(sources, sel, picture)?;
            let mut r = recolour(&f.bgra, f.width, f.height, seed, within, self.doc.color)?;
            let at = ((sel.left + r.area.left) as f32, (sel.top + r.area.top) as f32);
            let own = |part: Vec<&Item>| part.into_iter().cloned().collect::<Vec<Item>>();
            model::clear_glasses(&mut r.bgra, r.area.width() as u32, at, &under).then(|| (r, at, own(under), own(over)))
        });
        let Some((r, at, under, over)) = made else { return false };
        let bitmap = Bitmap::new(r.area.width() as u32, r.area.height() as u32, r.bgra);
        if self.register(&bitmap).is_none() {
            return false;
        }
        self.doc.recolour_between(at, bitmap, under, over);
        true
    }

    /// An eraser stroke begins at `p`: it takes the colour of a ring around the brush there. Only the box of the ring is put
    /// together (this runs at every press).
    pub fn pick_erase_color(&mut self, sources: &[Source], p: PtF) {
        let r = self.doc.new_width() / 2.0 + 3.0;
        let rect = FRect::from_pts(p, p).inflate(r + 1.0).to_rect(&self.doc.sel);
        // (a magnifying glass reads beyond any small box)
        let rect = if self.doc.items.iter().any(|i| matches!(i.kind, Kind::Lens { .. })) { self.doc.sel } else { rect };
        let Some(f) = self.composite(sources, rect) else { return };
        let ring = (0..64).map(|i| {
            let a = i as f32 / 64.0 * std::f32::consts::TAU;
            (p.0 + r * a.cos(), p.1 + r * a.sin())
        });
        if let Some(c) = common_colour(&f, rect, ring) {
            self.doc.erase_color = c;
        }
    }

    /// The arrow keys: the chosen area becomes a piece first, then it (or the selected item) moves.
    pub fn nudge(&mut self, sources: &[Source], d: PtF) {
        if let Some(r) = self.doc.area
            && let Some((bitmap, fill)) = self.take(sources, r)
        {
            self.doc.lift(bitmap, r, fill);
            self.doc.nudge_goes_on();
        }
        self.doc.nudge(d);
    }

    /// The arrow keys while the loupe is on: where the pointer at `at` (screen pixels) goes to be `d` picture pixels further. They
    /// are for the loupe while the area is being dragged out, and before there is anything they would move. `None`: they are not.
    pub fn aim(&mut self, at: (i32, i32), d: (i32, i32)) -> Option<(i32, i32)> {
        let free = !self.gesture.active() && self.doc.area.is_none() && self.doc.selected.is_none();
        let p = (at.0 as f32, at.1 as f32);
        if self.doc.tool != Tool::Area || !(self.gesture.choosing_area() || free) || !self.doc.sel_f().contains(p) {
            return None;
        }
        // from the pixel the pointer is on, in the picture, and back to the screen (the two differ when zoomed in)
        let (sel, z) = (self.doc.sel_f(), self.zoom());
        let here = self.to_doc(p);
        let want = ((here.0.round() + d.0 as f32).clamp(sel.l, sel.r), (here.1.round() + d.1 as f32).clamp(sel.t, sel.b));
        let screen = |v: f32, now: f32, was: f32, lo: f32, hi: f32| (was + (v - now) * z).clamp(lo, hi).round() as i32;
        let to = (screen(want.0, here.0, p.0, sel.l, sel.r), screen(want.1, here.1, p.1, sel.t, sel.b));
        self.stepped = Some(to);
        Some(to)
    }

    /// A drag inside the area is about to move it: the area becomes a piece.
    pub fn lift(&mut self, sources: &[Source], p: PtF) {
        let Some(r) = self.gesture.wants_lift(&self.doc, p) else { return };
        if let Some((bitmap, fill)) = self.take(sources, r) {
            self.gesture.lift(&mut self.doc, bitmap, fill);
        }
    }

    /// The area, else the selected piece, is remembered for pasting.
    pub fn copy_piece(&mut self, sources: &[Source]) {
        if let Some(r) = self.doc.area {
            if let Some((bitmap, _)) = self.take(sources, r) {
                self.doc.clip = Some((bitmap.clone(), self.doc.copied_area((r.l, r.t), &bitmap)));
            }
        } else if let Some(piece) = self.doc.selected_piece() {
            self.doc.clip = Some(piece);
        }
    }

    pub fn cut(&mut self, sources: &[Source]) {
        if let Some(r) = self.doc.area {
            if let Some((bitmap, fill)) = self.take(sources, r) {
                self.doc.clip = Some((bitmap.clone(), self.doc.copied_area((r.l, r.t), &bitmap)));
                self.doc.clear_area(r, fill);
            }
        } else if self.doc.selected_piece().is_some() {
            self.copy_piece(sources);
            self.doc.delete_selected();
        }
    }

    /// Delete: empties the area, else removes the selected item.
    pub fn delete(&mut self, sources: &[Source]) {
        match self.doc.area {
            Some(r) => {
                if let Some((_, fill)) = self.take(sources, r) {
                    self.doc.clear_area(r, fill);
                }
            }
            None => {
                self.doc.delete_selected();
            }
        }
    }
}

/// A picture for the buffer. The whole snip is rendered where it is written, as Copy renders it.
pub enum ToKeep {
    Cut(Frame),
    Whole { region: Rect, items: Vec<Item>, connect_steps: bool },
}

/// The colour most of the points have in `f`, the picture of `rect`; points outside are moved to its edge. Colours are counted in
/// coarse groups and the largest group is averaged, so that on a photo or a gradient no single odd pixel wins.
fn common_colour(f: &Frame, rect: Rect, points: impl Iterator<Item = PtF>) -> Option<Color> {
    let mut groups: HashMap<[u8; 3], (u32, [u32; 3])> = HashMap::new();
    for p in points {
        let x = (p.0.floor() as i32 - rect.left).clamp(0, rect.width() - 1) as usize;
        let y = (p.1.floor() as i32 - rect.top).clamp(0, rect.height() - 1) as usize;
        let i = (y * f.width as usize + x) * 4;
        let rgb = [f.bgra[i + 2], f.bgra[i + 1], f.bgra[i]];
        let g = groups.entry(rgb.map(|c| c >> 4)).or_default();
        g.0 += 1;
        for (sum, c) in g.1.iter_mut().zip(rgb) {
            *sum += u32::from(c);
        }
    }
    let (_, (n, sum)) = groups.into_iter().max_by_key(|(k, (n, _))| (*n, *k))?;
    let c = sum.map(|s| ((s + n / 2) / n) as u8);
    Some(Color(c[0], c[1], c[2]))
}

#[cfg(test)]
mod tests {
    // (explicit names: a glob would bring in the toolkit's `test` attribute)
    use super::{Annot, Color, FRect, Frame, Kind, Rect, Source, ToKeep, raster};
    use crate::annot::gesture::Done;
    use crate::annot::line::Dash;
    use crate::annot::model::{CensorMode, Handle, PieceChoice, PieceLook, Tool};

    const BACK: [u8; 4] = [200, 200, 200, 255];

    /// 100 x 100 of light grey with a red 10 x 10 square at (20, 20) whose left half is dark.
    fn sources() -> Vec<Source> {
        let mut f = Frame::filled(100, 100, BACK);
        for y in 20..30usize {
            for x in 20..30usize {
                let i = (y * 100 + x) * 4;
                f.bgra[i..i + 4].copy_from_slice(if x < 25 { &[0, 0, 40, 255] } else { &[0, 0, 255, 255] });
            }
        }
        vec![Source::from_frame(Rect::new(0, 0, 100, 100), f).unwrap()]
    }

    fn annot() -> Annot {
        Annot::new(Rect::new(0, 0, 100, 100), Rect::new(0, 0, 100, 100), 1.0)
    }

    fn export(a: &Annot, src: &[Source]) -> Frame {
        let parts: Vec<_> = src.iter().map(Source::part).collect();
        let mut f = super::crop_parts(&parts, a.doc.sel).unwrap();
        assert!(raster::render(&mut f, (0, 0), &a.doc.items, a.doc.connect_steps));
        f
    }

    const SQUARE: FRect = FRect { l: 20.0, t: 20.0, r: 30.0, b: 30.0 };

    #[test]
    fn a_cut_leaves_the_surrounding_colour_and_a_paste_puts_the_piece_elsewhere() {
        let (src, mut a) = (sources(), annot());
        a.doc.area = Some(SQUARE);
        a.cut(&src);
        assert_eq!(export(&a, &src).pixel(27, 27), BACK);
        assert!(a.doc.paste());
        let f = export(&a, &src);
        assert_eq!(f.pixel(36 + 7, 36 + 7), [0, 0, 255, 255], "16 px aside");
        assert_eq!(f.pixel(36 + 2, 36 + 2), [0, 0, 40, 255]);
        assert_eq!(f.pixel(22, 22), BACK);
        a.doc.undo();
        a.doc.undo();
        assert!(a.doc.items.is_empty(), "the cut and the paste are one step each");
    }

    #[test]
    fn a_piece_of_a_censored_area_holds_only_censored_pixels() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Censor;
        let mut c = a.doc.new_item(Kind::Censor { r: SQUARE, mode: CensorMode::Solid });
        c.color = Color(0, 255, 0);
        a.doc.add(c);
        a.doc.area = Some(SQUARE);
        a.copy_piece(&src);
        let (bitmap, _) = a.doc.clip.clone().unwrap();
        assert!(bitmap.bgra.as_chunks::<4>().0.iter().all(|p| *p == [0, 255, 0, 255]));
    }

    #[test]
    fn a_censor_made_after_a_paste_hides_the_pasted_piece_in_the_file_and_in_the_preview() {
        let (src, mut a) = (sources(), annot());
        a.doc.area = Some(SQUARE);
        a.copy_piece(&src);
        a.doc.paste();
        a.doc.tool = Tool::Censor;
        let mut c = a.doc.new_item(Kind::Censor { r: FRect { l: 36.0, t: 36.0, r: 46.0, b: 46.0 }, mode: CensorMode::Solid });
        c.color = Color(0, 255, 0);
        let id = a.doc.add(c);
        assert_eq!(export(&a, &src).pixel(40, 40), [0, 255, 0, 255]);
        a.refresh_patches(&src);
        assert_eq!(&a.patch_bytes(id).unwrap()[0..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn a_piece_pasted_over_an_erased_place_is_seen_and_the_eraser_covers_what_was_drawn() {
        let (src, mut a) = (sources(), annot());
        a.doc.area = Some(SQUARE);
        a.copy_piece(&src);
        a.doc.tool = Tool::Line;
        let line = a.doc.new_item(Kind::line((35.0, 40.0), (50.0, 40.0)));
        a.doc.add(line);
        a.doc.tool = Tool::Eraser;
        a.doc.size = 2;
        a.pick_erase_color(&src, (42.0, 80.0));
        assert_eq!(a.doc.erase_color, Color(200, 200, 200));
        let rub = a.doc.new_item(Kind::Erase(vec![(42.0, 40.0)]));
        a.doc.add(rub);
        assert_eq!(export(&a, &src).pixel(42, 40), BACK, "the line is rubbed out");
        a.doc.paste();
        assert_eq!(export(&a, &src).pixel(43, 43), [0, 0, 255, 255]);
    }

    #[test]
    fn dragging_the_area_moves_it_in_one_step_and_keeps_it_inside_the_snip() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Area;
        for (p, down) in [((20.0, 20.0), true), ((30.0, 30.0), false)] {
            if down {
                a.gesture.press(&mut a.doc, p, false);
            } else {
                a.gesture.released(&mut a.doc, p, false);
            }
        }
        assert_eq!(a.doc.area, Some(SQUARE));
        a.gesture.press(&mut a.doc, (25.0, 25.0), false);
        a.lift(&src, (500.0, 500.0));
        a.gesture.moved(&mut a.doc, (500.0, 500.0), false);
        a.gesture.released(&mut a.doc, (500.0, 500.0), false);
        let f = export(&a, &src);
        assert_eq!(f.pixel(97, 97), [0, 0, 255, 255], "stopped at the corner");
        assert_eq!(f.pixel(27, 27), BACK);
        a.doc.undo();
        assert!(a.doc.items.is_empty());
    }

    #[test]
    fn a_piece_of_part_of_a_pixelated_area_holds_what_the_export_shows_there() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Censor;
        let c = a.doc.new_item(Kind::Censor { r: SQUARE, mode: CensorMode::Pixelate });
        a.doc.add(c);
        let whole = export(&a, &src);
        a.doc.area = Some(FRect { l: 23.0, t: 18.0, r: 33.0, b: 23.0 });
        a.copy_piece(&src);
        let (bitmap, _) = a.doc.clip.clone().unwrap();
        for y in 0..5u32 {
            for x in 0..10u32 {
                let i = ((y * 10 + x) * 4) as usize;
                assert_eq!(bitmap.bgra[i..i + 4], whole.pixel(23 + x, 18 + y), "{x},{y}");
            }
        }
    }

    #[test]
    fn a_fill_recolours_the_background_and_a_second_one_recolours_it_again() {
        let (src, mut a) = (sources(), annot());
        a.doc.color = Color(0, 255, 0);
        assert!(a.fill(&src, (5.0, 5.0), None));
        assert_eq!(export(&a, &src).pixel(80, 80), [0, 255, 0, 255]);
        assert_eq!(export(&a, &src).pixel(27, 27), [0, 0, 255, 255]);
        assert!(!a.fill(&src, (5.0, 5.0), None), "already that colour");
        assert_eq!(a.doc.undo_depth(), 1);
        a.doc.color = Color(255, 0, 0);
        assert!(a.fill(&src, (5.0, 5.0), None));
        assert_eq!(export(&a, &src).pixel(80, 80), [0, 0, 255, 255]);
    }

    #[test]
    fn a_fill_never_brings_back_what_a_censor_hides() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Censor;
        let mut c = a.doc.new_item(Kind::Censor { r: SQUARE, mode: CensorMode::Solid });
        c.color = Color(200, 200, 200);
        a.doc.add(c);
        a.doc.color = Color(0, 255, 0);
        assert!(a.fill(&src, (5.0, 5.0), None));
        let f = export(&a, &src);
        assert_eq!(f.pixel(22, 22), [0, 255, 0, 255], "the block was page colour, and is filled with it");
        assert_eq!(f.pixel(27, 27), [0, 255, 0, 255], "no red comes through");
    }

    #[test]
    fn a_censor_moved_after_a_fill_still_hides_what_is_under_it() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Censor;
        let mut c = a.doc.new_item(Kind::Censor { r: FRect { l: 60.0, t: 60.0, r: 74.0, b: 74.0 }, mode: CensorMode::Solid });
        c.color = Color(255, 0, 255);
        let id = a.doc.add(c);
        a.doc.color = Color(0, 255, 0);
        assert!(a.fill(&src, (5.0, 5.0), None));
        let moved = a.doc.item(id).unwrap().moved((-42.0, -42.0));
        a.doc.replace_item(id, moved);
        let f = export(&a, &src);
        for (x, y) in (18..32).flat_map(|y| (18..32).map(move |x| (x, y))) {
            assert_eq!(f.pixel(x, y), [255, 0, 255, 255], "({x}, {y})");
        }
    }

    #[test]
    fn a_fill_in_a_snip_away_from_the_screens_corner_lands_where_it_was_made() {
        // a monitor left of and above the main one; the snip begins at (-90, -80) of the virtual screen
        let screen = Rect::new(-100, -100, 0, 0);
        let mut f = Frame::filled(100, 100, BACK);
        for y in 20..30usize {
            for x in 20..30usize {
                let i = (y * 100 + x) * 4;
                f.bgra[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let src = vec![Source::from_frame(screen, f).unwrap()];
        let sel = Rect::new(-90, -80, -40, -30);
        let mut a = Annot::new(sel, screen, 1.0);
        a.doc.color = Color(0, 255, 0);
        let shown = |a: &Annot| {
            let parts: Vec<_> = src.iter().map(Source::part).collect();
            let mut f = super::crop_parts(&parts, sel).unwrap();
            assert!(raster::render(&mut f, (sel.left, sel.top), &a.doc.items, a.doc.connect_steps));
            f
        };
        // a click in the red square (10..20 of the snip across, 0..10 down) recolours just that
        assert!(a.fill(&src, (-75.5, -75.5), None));
        let f = shown(&a);
        assert_eq!((f.pixel(10, 0), f.pixel(19, 9)), ([0, 255, 0, 255], [0, 255, 0, 255]));
        assert_eq!((f.pixel(9, 0), f.pixel(20, 9), f.pixel(10, 10)), (BACK, BACK, BACK));
        // a box recolours its own part of the page and no more
        a.doc.color = Color(255, 0, 0);
        assert!(a.fill(&src, (-60.0, -50.0), Some(FRect { l: -60.0, t: -50.0, r: -50.0, b: -40.0 })));
        let f = shown(&a);
        assert_eq!((f.pixel(30, 30), f.pixel(39, 39)), ([0, 0, 255, 255], [0, 0, 255, 255]));
        assert_eq!((f.pixel(29, 30), f.pixel(40, 39), f.pixel(30, 40)), (BACK, BACK, BACK));
    }

    #[test]
    fn the_arrows_between_markers_are_erased_like_drawings_and_lie_over_a_censor() {
        let (src, mut a) = (sources(), annot());
        a.doc.connect_steps = true;
        let mut c = a.doc.new_item(Kind::Censor { r: FRect { l: 40.0, t: 60.0, r: 60.0, b: 80.0 }, mode: CensorMode::Solid });
        c.color = Color(0, 255, 0);
        a.doc.add(c);
        a.doc.tool = Tool::Number;
        for (n, x) in [(1, 15.0), (2, 85.0)] {
            let m = a.doc.new_item(Kind::number((x, 70.0), n, None));
            a.doc.add(m);
        }
        let row = |f: &Frame| (40..60).filter(|x| f.pixel(*x, 70) != [0, 255, 0, 255]).count();
        assert!(row(&export(&a, &src)) > 0, "the arrow shows over the censor");
        a.doc.tool = Tool::Eraser;
        a.doc.size = 2;
        let rub = a.doc.new_item(Kind::Erase(vec![(50.0, 40.0), (50.0, 95.0)]));
        a.doc.add(rub);
        let f = export(&a, &src);
        assert!((45..55).all(|x| f.pixel(x, 70) == [255, 255, 255, 255]), "rubbed out");
    }

    #[test]
    fn zoomed_points_go_to_the_picture_and_back_and_the_view_stays_in_the_snip() {
        // a monitor left of the main one at 150 %
        let m = crate::snip::geom::Monitor { rect: Rect::new(-2560, -400, 0, 1040), scale: 1.5 };
        let mut a = Annot::new(Rect::new(-2000, -100, -1400, 300), Rect::new(-2560, -400, 0, 1040), 1.5);
        a.zoom_by(3.0, Some((-1400.0, 300.0)));
        assert_eq!(a.zoom(), 3.0);
        let v = a.view(&m);
        for screen in [(-2000.0, -100.0), (-1700.0, 100.0), (-1400.0, 300.0)] {
            let p = a.to_doc(screen);
            assert!(a.doc.sel_f().inflate(0.01).contains(p), "{p:?}");
            // the view draws that picture point where the screen point is
            let window = ((screen.0 + 2560.0) / 1.5, (screen.1 + 400.0) / 1.5);
            let back = v.back(window);
            assert!((back.0 - p.0).abs() < 0.01 && (back.1 - p.1).abs() < 0.01, "{back:?} {p:?}");
        }
        assert!((a.to_doc((-1400.0, 300.0)).0 - -1400.0).abs() < 0.01, "the corner stayed where it was");
        a.doc.set_sel(FRect { l: -2000.0, t: -100.0, r: -1500.0, b: 300.0 });
        assert_eq!(a.zoom(), 1.0, "another rectangle is shown as it is");
    }

    #[test]
    fn zoom_alone_changes_nothing_and_a_screen_point_shows_the_picture_point_under_it() {
        let (src, mut a) = (sources(), annot());
        let before = export(&a, &src);
        a.zoom_by(4.0, Some((0.0, 0.0)));
        assert_eq!(export(&a, &src), before);
        // screen (40, 40) shows picture (10, 10)
        assert_eq!(a.to_doc((40.0, 40.0)), (10.0, 10.0));
    }

    #[test]
    fn many_small_steps_of_the_wheel_zoom_in() {
        let mut a = annot();
        for _ in 0..30 {
            a.zoom_by(1.25f32.powf(0.02), None);
        }
        assert!(a.zoom() > 1.1, "{}", a.zoom());
        for _ in 0..40 {
            a.zoom_by(1.25f32.powf(-0.02), None);
        }
        assert_eq!(a.zoom(), 1.0);
    }

    #[test]
    fn a_magnifying_glass_shows_only_censored_pixels_and_its_preview_is_the_files() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Censor;
        let mut c = a.doc.new_item(Kind::Censor { r: SQUARE, mode: CensorMode::Solid });
        c.color = Color(0, 255, 0);
        a.doc.add(c);
        a.doc.tool = Tool::Lens;
        a.doc.size = 0;
        let mut glass = a.doc.new_item(Kind::Lens { at: (25.0, 25.0) });
        glass.width = 8.0;
        let id = a.doc.add(glass);
        let f = export(&a, &src);
        // the disc's middle shows the middle of the square twice as large: all of it green, nothing of the red under it
        for y in 21..29 {
            for x in 21..29 {
                assert_eq!(f.pixel(x, y), [0, 255, 0, 255], "{x},{y}");
            }
        }
        a.refresh_patches(&src);
        let preview = a.patch_bytes(id).unwrap().to_vec();
        let r = a.doc.item(id).unwrap().bounds().inflate(1.0).to_rect(&a.doc.sel);
        for y in 0..r.height() {
            for x in 0..r.width() {
                let i = ((y * r.width() + x) * 4) as usize;
                assert_eq!(preview[i..i + 4], f.pixel((r.left + x) as u32, (r.top + y) as u32), "{x},{y}");
            }
        }
    }

    #[test]
    fn a_censor_made_after_a_magnifying_glass_hides_it() {
        let (src, mut a) = (sources(), annot());
        let mut glass = a.doc.new_item(Kind::Lens { at: (25.0, 25.0) });
        glass.width = 10.0;
        a.doc.add(glass);
        let mut c = a.doc.new_item(Kind::Censor { r: FRect { l: 10.0, t: 10.0, r: 40.0, b: 40.0 }, mode: CensorMode::Solid });
        c.color = Color(0, 255, 0);
        a.doc.add(c);
        assert_eq!(export(&a, &src).pixel(25, 25), [0, 255, 0, 255]);
    }

    #[test]
    fn a_chosen_area_is_lifted_by_an_arrow_key_and_the_whole_run_is_one_step() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Area;
        a.doc.area = Some(SQUARE);
        for _ in 0..5 {
            a.nudge(&src, (1.0, 0.0));
        }
        let f = export(&a, &src);
        assert_eq!(f.pixel(34, 25), [0, 0, 255, 255]);
        assert_eq!(f.pixel(22, 25), BACK);
        assert_eq!(a.doc.undo_depth(), 1);
        for _ in 0..200 {
            a.nudge(&src, (10.0, 10.0));
        }
        assert_eq!(export(&a, &src).pixel(99, 99), [0, 0, 255, 255], "stopped at the corner");
        assert_eq!(a.doc.undo_depth(), 1);
        a.doc.undo();
        assert!(a.doc.items.is_empty());
    }

    /// The square copied and pasted at (36, 36), then shown `size` large with this opacity.
    fn pasted(a: &mut Annot, src: &[Source], size: u32, opacity: u8) -> u32 {
        a.doc.area = Some(SQUARE);
        a.copy_piece(src);
        assert!(a.doc.paste());
        let id = a.doc.selected.unwrap();
        let mut it = a.doc.item(id).unwrap().clone();
        let Kind::Piece { size: s, look, .. } = &mut it.kind else { panic!() };
        (*s, look.opacity) = ((size, size), opacity);
        a.doc.replace_item(id, it);
        id
    }

    #[test]
    fn a_censor_over_a_shrunk_piece_hides_it_in_the_file_and_in_the_preview() {
        let (src, mut a) = (sources(), annot());
        pasted(&mut a, &src, 6, 100);
        a.doc.tool = Tool::Censor;
        let r = FRect { l: 36.0, t: 36.0, r: 42.0, b: 42.0 };
        let id = put(&mut a, Kind::Censor { r, mode: CensorMode::Solid }, Color(0, 255, 0), 1.0);
        all(&export(&a, &src), (36, 36, 42, 42), GREEN, "in the file");
        a.refresh_patches(&src);
        assert!(a.patch_bytes(id).unwrap().as_chunks::<4>().0.iter().all(|p| *p == GREEN), "on the screen");
    }

    #[test]
    fn a_glass_made_before_a_piece_shows_it_as_faded_as_it_is() {
        for (opacity, want) in [(100, [200, 200, 200, 255]), (50, [100, 100, 227, 255])] {
            let (src, mut a) = (sources(), annot());
            // a glass over the red half of the square, then a piece of the grey page laid over the square
            let lens = put(&mut a, Kind::Lens { at: (27.0, 25.0) }, Color(0, 0, 255), 12.0);
            a.doc.area = Some(FRect { l: 60.0, t: 60.0, r: 70.0, b: 70.0 });
            a.copy_piece(&src);
            assert!(a.doc.paste());
            let id = a.doc.selected.unwrap();
            let mut it = a.doc.item(id).unwrap().moved((20.0 - 76.0, 20.0 - 76.0));
            let Kind::Piece { look, .. } = &mut it.kind else { panic!() };
            look.opacity = opacity;
            a.doc.replace_item(id, it);
            let f = export(&a, &src);
            // (beside the piece, in the glass: it shows (29, 25), where the piece lies over red)
            let p = f.pixel(31, 25);
            assert!(p.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2), "{opacity} %: {p:?}");
            a.refresh_patches(&src);
            let r = a.doc.item(lens).unwrap().bounds().inflate(1.0).to_rect(&a.doc.sel);
            let i = (((25 - r.top) * r.width() + 31 - r.left) * 4) as usize;
            assert_eq!(a.patch_bytes(lens).unwrap()[i..i + 4], p, "{opacity} %: on the screen");
        }
    }

    #[test]
    fn a_colour_or_a_size_touches_a_piece_only_when_it_has_a_border() {
        let (src, mut a) = (sources(), annot());
        pasted(&mut a, &src, 10, 100);
        a.doc.set_color(Color(0, 0, 255));
        a.doc.set_size(2);
        assert_eq!(a.doc.undo_depth(), 1, "the paste alone");
        // the border takes the colour and size chosen before it was on
        a.doc.choose_piece(PieceChoice::Border(Some(Dash::Solid)));
        let it = a.doc.item(a.doc.selected.unwrap()).unwrap().clone();
        assert_eq!((it.color, it.width), (Color(0, 0, 255), 7.0));
        assert_eq!(export(&a, &src).pixel(33, 40), BLUE);
        a.doc.set_color(Color(0, 255, 0));
        assert_eq!(export(&a, &src).pixel(33, 40), GREEN);
        a.doc.set_size(0);
        assert_eq!(a.doc.item(it.id).unwrap().width, 2.5);
        assert_eq!(a.doc.undo_depth(), 4);
        a.doc.undo();
        a.doc.undo();
        a.doc.undo();
        assert_eq!(a.doc.piece_shown(), Some((it.id, PieceLook::default())));
        assert_eq!(a.doc.piece_look.border, Some(Dash::Solid), "later pieces get it all the same");
    }

    #[test]
    fn a_formatted_piece_is_copied_with_its_size_and_look_and_new_ones_start_with_the_last_choice() {
        let (src, mut a) = (sources(), annot());
        let first = pasted(&mut a, &src, 6, 100);
        a.doc.choose_piece(PieceChoice::Border(Some(Dash::Dashed)));
        a.doc.choose_piece(PieceChoice::Shadow(true));
        a.doc.choose_piece(PieceChoice::Opacity(50));
        a.copy_piece(&src);
        a.doc.piece_look = PieceLook::default();
        a.doc.set_color(Color(0, 255, 0));
        a.doc.selected = None;
        assert!(a.doc.paste());
        let (was, now) = (a.doc.item(first).unwrap().clone(), a.doc.item(a.doc.selected.unwrap()).unwrap().clone());
        let (Kind::Piece { size, look, .. }, Kind::Piece { size: s, look: l, .. }) = (&was.kind, &now.kind) else { panic!() };
        assert_eq!((size, look), (s, l));
        assert_eq!(was.width, now.width);
        assert_ne!(now.color, Color(0, 255, 0), "the copy keeps its border's colour");
        assert_ne!(was.picture_rect().l, now.picture_rect().l);
    }

    fn kept(a: &mut Annot, src: &[Source]) -> Frame {
        match a.for_buffer(src).unwrap() {
            ToKeep::Cut(f) => f,
            ToKeep::Whole { region, items, connect_steps } => crate::shot::finish::crop_annotated(src, region, &items, connect_steps).unwrap(),
        }
    }

    #[test]
    fn a_saved_area_or_piece_holds_the_censor_over_it_and_no_dim() {
        let (src, mut a) = (sources(), annot());
        pasted(&mut a, &src, 10, 100);
        put(&mut a, Kind::Censor { r: FRect { l: 36.0, t: 36.0, r: 41.0, b: 46.0 }, mode: CensorMode::Solid }, Color(0, 255, 0), 1.0);
        put(&mut a, Kind::Spotlight(FRect { l: 80.0, t: 80.0, r: 90.0, b: 90.0 }), Color(0, 0, 0), 1.0);
        // the selected piece: its picture alone, as it is seen
        let f = kept(&mut a, &src);
        assert_eq!((f.width, f.height), (10, 10));
        all(&f, (0, 0, 5, 10), GREEN, "censored");
        assert_eq!(f.pixel(7, 5), [0, 0, 255, 255], "not dimmed");
        // an area over both
        a.doc.area = Some(FRect { l: 30.0, t: 30.0, r: 50.0, b: 50.0 });
        let f = kept(&mut a, &src);
        assert_eq!((f.width, f.height), (20, 20));
        all(&f, (6, 6, 11, 16), GREEN, "censored in the area");
        assert_eq!(f.pixel(1, 1), BACK);
        // the whole snip is what Copy gives, dim and all
        (a.doc.area, a.doc.selected) = (None, None);
        assert_eq!(kept(&mut a, &src), export(&a, &src));
    }

    #[test]
    fn a_cropped_piece_is_saved_and_copied_as_it_is_shown_and_its_copy_can_be_uncropped() {
        let (src, mut a) = (sources(), annot());
        a.doc.area = Some(FRect { l: 10.0, t: 10.0, r: 50.0, b: 50.0 });
        a.copy_piece(&src);
        assert!(a.doc.paste());
        let first = a.doc.selected.unwrap();
        // the right half alone is left: the red square is in its middle
        a.doc.area = None;
        let whole = kept(&mut a, &src);
        let it = a.doc.item(first).unwrap().clone();
        let r = it.picture_rect();
        let mid = (r.t + r.b) / 2.0;
        a.doc.tool = Tool::Select;
        let cut = a.doc.cropped_piece(&it, Handle::W, (r.l, mid), (r.l + 20.0, mid));
        a.doc.replace_item(first, cut);
        let f = kept(&mut a, &src);
        assert_eq!((f.width, f.height), (20, 40));
        assert!((0..20).all(|x| f.pixel(x, 15) == whole.pixel(x + 20, 15)), "the shown pixels alone");
        a.copy_piece(&src);
        a.doc.selected = None;
        assert!(a.doc.paste());
        let copy = a.doc.item(a.doc.selected.unwrap()).unwrap().clone();
        let (Kind::Piece { shown, .. }, r) = (&copy.kind, copy.picture_rect()) else { panic!() };
        assert_eq!((shown.x, shown.w, r.width()), (20, 20, 20.0));
        let back = a.doc.cropped_piece(&copy, Handle::W, (r.l, r.t), (r.l - 90.0, r.t));
        assert_eq!(back.picture_rect().width(), 40.0);
    }

    #[test]
    fn crop_mode_ends_when_left_or_when_a_tool_is_chosen() {
        let (src, mut a) = (sources(), annot());
        pasted(&mut a, &src, 10, 100);
        a.doc.toggle_crop();
        assert!(a.leave_crop() && a.doc.cropping().is_none() && a.doc.selected.is_some());
        assert!(!a.leave_crop(), "nothing left to leave: Enter finishes the snip again");
        a.doc.toggle_crop();
        a.pick_tool(Tool::Select);
        assert_eq!(a.doc.cropping(), None);
    }

    #[test]
    fn an_inserted_picture_leaves_room_is_never_enlarged_and_a_second_lies_beside_it() {
        let insert = |w, h| {
            let mut a = Annot::new(Rect::new(0, 0, 800, 600), Rect::new(0, 0, 800, 600), 1.0);
            a.insert(Frame::filled(w, h, BACK));
            let r = a.doc.items[0].picture_rect();
            ((r.l, r.t, r.width(), r.height()), a)
        };
        let (small, mut a) = insert(200, 100);
        assert_eq!(small, (300.0, 250.0, 200.0, 100.0));
        assert_eq!((a.doc.tool, a.doc.selected), (Tool::Select, Some(a.doc.items[0].id)));
        assert_eq!(a.doc.undo_depth(), 1);
        a.insert(Frame::filled(200, 100, BACK));
        assert_eq!(a.doc.items[1].picture_rect().l, 316.0);
        a.doc.undo();
        a.doc.undo();
        assert!(a.doc.items.is_empty());
        assert_eq!(insert(1600, 900).0, (80.0, 120.0, 640.0, 360.0));
        assert_eq!(insert(800, 600).0, (80.0, 60.0, 640.0, 480.0));
    }

    #[test]
    fn the_arrow_keys_aim_the_loupe_until_there_is_something_to_move() {
        let mut a = annot();
        a.doc.tool = Tool::Area;
        assert_eq!(a.aim((50, 50), (1, 0)), Some((51, 50)));
        assert_eq!(a.aim((99, 99), (10, 10)), Some((100, 100)), "stops at the snip's edge");
        assert_eq!(a.aim((500, 50), (1, 0)), None, "the pointer is outside the snip");
        // while the area is dragged out
        a.gesture.press(&mut a.doc, (20.0, 20.0), false);
        a.gesture.moved(&mut a.doc, (60.0, 60.0), false);
        assert_eq!(a.aim((60, 60), (0, -1)), Some((60, 59)));
        a.gesture.released(&mut a.doc, (60.0, 60.0), false);
        assert_eq!(a.aim((60, 60), (1, 0)), None, "there is an area: the keys move it");
        a.doc.area = None;
        // zoomed in four times, one picture pixel is four of the screen's
        a.zoom_by(4.0, Some((50.0, 50.0)));
        assert_eq!(a.aim((50, 50), (1, 0)), Some((54, 50)));
        a.doc.tool = Tool::Rect;
        assert_eq!(a.aim((50, 50), (1, 0)), None);
    }

    #[test]
    fn what_is_hidden_after_a_glass_was_placed_is_hidden_in_the_glass_too() {
        // over the square only: the glass enlarges it to twice the size, well beyond what is hidden
        let censor = Kind::Censor { r: SQUARE, mode: CensorMode::Solid };
        let fill = Kind::Fill(SQUARE);
        let erase = Kind::Erase(vec![(SQUARE.l, 25.0), (SQUARE.r, 25.0)]);
        for (kind, width) in [(censor, 1.0), (fill, 1.0), (erase, SQUARE.b - SQUARE.t + 2.0)] {
            let (src, mut a) = (sources(), annot());
            let mut glass = a.doc.new_item(Kind::Lens { at: (25.0, 25.0) });
            glass.width = 14.0;
            let id = a.doc.add(glass);
            let mut hider = a.doc.new_item(kind.clone());
            (hider.color, hider.width) = (Color(0, 255, 0), width);
            a.doc.add(hider);
            let red = |p: &[u8]| p[2] > p[1].saturating_add(40) && p[2] > p[0].saturating_add(40);
            // (the ring is the glass's own red: look inside it)
            let inside = |x: i32, y: i32| ((x as f32 + 0.5 - 25.0).powi(2) + (y as f32 + 0.5 - 25.0).powi(2)).sqrt() < 12.0;
            let f = export(&a, &src);
            for y in 0..100 {
                for x in 0..100 {
                    assert!(!inside(x, y) || !red(&f.pixel(x as u32, y as u32)), "{kind:?}: the original shows at {x},{y}");
                }
            }
            a.refresh_patches(&src);
            let r = a.doc.item(id).unwrap().bounds().inflate(1.0).to_rect(&a.doc.sel);
            let preview = a.patch_bytes(id).unwrap();
            for y in r.top..r.bottom {
                for x in r.left..r.right {
                    let i = (((y - r.top) * r.width() + x - r.left) * 4) as usize;
                    assert!(!inside(x, y) || !red(&preview[i..i + 4]), "{kind:?}: and on the screen at {x},{y}");
                }
            }
        }
    }

    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];

    fn put(a: &mut Annot, kind: Kind, color: Color, width: f32) -> u32 {
        let mut it = a.doc.new_item(kind);
        (it.color, it.width) = (color, width);
        a.doc.add(it)
    }

    fn rub(a: &mut Annot, points: &[(f32, f32)], width: f32) -> u32 {
        put(a, Kind::Erase(points.to_vec()), Color(255, 255, 255), width)
    }

    fn arrow(a: &mut Annot) -> u32 {
        put(a, Kind::arrow((10.0, 50.0), (50.0, 50.0)), Color(0, 0, 255), 3.0)
    }

    fn mark(a: &mut Annot, n: u32, x: f32) -> u32 {
        put(a, Kind::number((x, 70.0), n, None), Color(0, 0, 255), 5.0)
    }

    /// A click on the page, away from everything the tests draw.
    fn fill_page(a: &mut Annot, src: &[Source]) {
        a.doc.color = Color(0, 255, 0);
        assert!(a.fill(src, (2.5, 2.5), None));
    }

    fn shift(a: &mut Annot, id: u32, d: (f32, f32)) {
        let moved = a.doc.item(id).unwrap().moved(d);
        a.doc.replace_item(id, moved);
    }

    fn all(f: &Frame, r: (u32, u32, u32, u32), want: [u8; 4], what: &str) {
        for (x, y) in (r.1..r.3).flat_map(|y| (r.0..r.2).map(move |x| (x, y))) {
            assert_eq!(f.pixel(x, y), want, "{what}: ({x}, {y})");
        }
    }

    #[test]
    fn a_drawing_made_before_a_far_cover_is_moved_or_deleted_after_a_fill_without_a_trace() {
        for (what, cover) in [("eraser", Kind::Erase(vec![(80.0, 85.0)])), ("glass", Kind::Lens { at: (80.0, 85.0) })] {
            let (src, mut a) = (sources(), annot());
            let id = arrow(&mut a);
            put(&mut a, cover, Color(255, 255, 255), 8.0);
            let before = a.doc.items.clone();
            fill_page(&mut a, &src);
            assert_eq!(export(&a, &src).pixel(25, 50), BLUE, "{what}");
            assert_eq!(a.doc.top_hit((25.0, 50.0)), Some(id), "{what}: still picked up");
            shift(&mut a, id, (0.0, 20.0));
            let f = export(&a, &src);
            all(&f, (5, 35, 60, 60), GREEN, what);
            assert_eq!(f.pixel(25, 70), BLUE, "{what}: it is where it was moved to");
            a.doc.selected = Some(id);
            assert!(a.doc.delete_selected());
            all(&export(&a, &src), (5, 35, 60, 80), GREEN, what);
            a.doc.undo();
            a.doc.undo();
            assert_eq!(a.doc.items, before, "{what}: the fill is one step, the order with it");
        }
    }

    #[test]
    fn a_drawing_partly_erased_before_a_fill_stays_erased_and_in_place() {
        let (src, mut a) = (sources(), annot());
        let id = arrow(&mut a);
        // (only the side of the head is rubbed out, beyond the box of the arrow's two ends)
        rub(&mut a, &[(35.0, 57.0)], 6.0);
        rub(&mut a, &[(20.0, 45.0), (20.0, 55.0)], 6.0);
        fill_page(&mut a, &src);
        let f = export(&a, &src);
        assert_eq!((f.pixel(12, 50), f.pixel(20, 50), f.pixel(28, 50)), (BLUE, WHITE, BLUE));
        assert_eq!(a.doc.top_hit((28.0, 50.0)), None, "part of the filled picture");
        assert!(a.doc.items.iter().any(|i| i.id == id));
    }

    #[test]
    fn a_stroke_inside_a_big_frame_or_beside_a_slanting_line_does_not_hold_them() {
        let (src, mut a) = (sources(), annot());
        let frame = put(&mut a, Kind::rect(FRect { l: 8.0, t: 8.0, r: 92.0, b: 92.0 }), Color(0, 0, 255), 2.0);
        let line = put(&mut a, Kind::line((12.0, 88.0), (88.0, 12.0)), Color(0, 0, 255), 2.0);
        rub(&mut a, &[(75.0, 75.0)], 8.0);
        a.doc.color = Color(0, 255, 0);
        assert!(a.fill(&src, (2.5, 2.5), None));
        assert_eq!(a.doc.top_hit((8.0, 40.0)), Some(frame));
        assert_eq!(a.doc.top_hit((50.0, 50.0)), Some(line));
        assert_eq!(export(&a, &src).pixel(15, 40), GREEN, "the fill goes on under the frame");
    }

    #[test]
    fn a_fill_brings_back_no_drawing_that_a_censor_hides() {
        // the censor lies over the line only because a cover was made in between
        for cover in [Kind::Lens { at: (80.0, 85.0) }, Kind::Erase(vec![(80.0, 85.0)])] {
            let (src, mut a) = (sources(), annot());
            let line = put(&mut a, Kind::line((15.0, 50.0), (45.0, 50.0)), Color(0, 0, 255), 3.0);
            put(&mut a, cover, Color(255, 255, 255), 8.0);
            let censor = put(&mut a, Kind::Censor { r: FRect { l: 10.0, t: 40.0, r: 60.0, b: 60.0 }, mode: CensorMode::Solid }, Color(255, 0, 255), 1.0);
            all(&export(&a, &src), (10, 40, 60, 60), [255, 0, 255, 255], "before");
            fill_page(&mut a, &src);
            a.refresh_patches(&src);
            assert!(a.patch_bytes(censor).unwrap().as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 255, 255]), "and on the screen");
            all(&export(&a, &src), (10, 40, 60, 60), [255, 0, 255, 255], "after");
            assert_eq!(a.doc.top_hit((30.0, 50.0)).filter(|id| *id == line), None);
            fill_page_again(&mut a, &src);
            all(&export(&a, &src), (10, 40, 60, 60), [255, 0, 255, 255], "after two");
        }
    }

    #[test]
    fn a_fill_that_runs_through_a_censor_of_the_pages_colour_shows_nothing_of_what_it_hides() {
        for cover in [Kind::Lens { at: (80.0, 85.0) }, Kind::Erase(vec![(80.0, 85.0)])] {
            let (src, mut a) = (sources(), annot());
            put(&mut a, Kind::line((15.0, 50.0), (45.0, 50.0)), Color(0, 0, 255), 3.0);
            put(&mut a, cover, Color(255, 255, 255), 8.0);
            put(&mut a, Kind::Censor { r: FRect { l: 10.0, t: 40.0, r: 60.0, b: 60.0 }, mode: CensorMode::Solid }, Color(200, 200, 200), 1.0);
            let hidden = a.doc.items.clone();
            // (a click on the page, one on the censor over the line, and boxes that start there)
            let in_box = FRect { l: 12.0, t: 42.0, r: 58.0, b: 58.0 };
            for (from, within) in [((2.5, 2.5), None), ((30.5, 50.5), None), ((30.5, 50.5), Some(in_box))] {
                a.doc.items = hidden.clone();
                a.doc.color = Color(0, 255, 0);
                assert!(a.fill(&src, from, within));
                let r = if within.is_some() { (12, 42, 58, 58) } else { (10, 40, 60, 60) };
                all(&export(&a, &src), r, GREEN, &format!("the line is hidden, {from:?} {within:?}"));
            }
        }
    }

    fn fill_page_again(a: &mut Annot, src: &[Source]) {
        a.doc.color = Color(0, 200, 200);
        assert!(a.fill(src, (2.5, 2.5), None));
    }

    #[test]
    fn a_censor_moved_or_made_after_a_fill_hides_what_it_would_have_hidden_without_it() {
        let hider = |r| Kind::Censor { r, mode: CensorMode::Solid };
        let over = FRect { l: 10.0, t: 40.0, r: 60.0, b: 60.0 };
        for made_after in [false, true] {
            let (src, mut a) = (sources(), annot());
            put(&mut a, Kind::line((15.0, 50.0), (45.0, 50.0)), Color(0, 0, 255), 3.0);
            put(&mut a, Kind::Lens { at: (50.0, 50.0) }, Color(0, 0, 255), 6.0);
            rub(&mut a, &[(90.0, 10.0)], 6.0);
            let censor = (!made_after).then(|| put(&mut a, hider(over.translate((20.0, 30.0))), Color(255, 0, 255), 1.0));
            fill_page(&mut a, &src);
            match censor {
                Some(id) => shift(&mut a, id, (-20.0, -30.0)),
                None => {
                    put(&mut a, hider(over), Color(255, 0, 255), 1.0);
                }
            }
            all(&export(&a, &src), (10, 40, 60, 60), [255, 0, 255, 255], if made_after { "made" } else { "moved" });
            fill_page_again(&mut a, &src);
            all(&export(&a, &src), (10, 40, 60, 60), [255, 0, 255, 255], "and after another fill");
        }
    }

    #[test]
    fn a_glass_placed_before_a_fill_shows_the_filled_page_and_can_still_be_moved() {
        for covers in [vec![], vec![(85.0, 15.0)]] {
            let (src, mut a) = (sources(), annot());
            let id = put(&mut a, Kind::Lens { at: (60.0, 60.0) }, Color(0, 0, 255), 14.0);
            if !covers.is_empty() {
                rub(&mut a, &covers, 8.0);
            }
            fill_page(&mut a, &src);
            let f = export(&a, &src);
            all(&f, (53, 53, 67, 67), GREEN, "in the glass");
            a.refresh_patches(&src);
            let r = a.doc.item(id).unwrap().bounds().inflate(1.0).to_rect(&a.doc.sel);
            let preview = a.patch_bytes(id).unwrap();
            for (x, y) in (r.top..r.bottom).flat_map(|y| (r.left..r.right).map(move |x| (x, y))) {
                let i = (((y - r.top) * r.width() + x - r.left) * 4) as usize;
                assert_eq!(preview[i..i + 4], f.pixel(x as u32, y as u32), "on the screen at {x},{y}");
            }
            assert_eq!(a.doc.top_hit((60.0, 60.0)), Some(id));
            // over the dark and red square: that is what it shows now, and the page is whole where it was
            shift(&mut a, id, (-35.0, -35.0));
            let f = export(&a, &src);
            all(&f, (42, 42, 80, 80), GREEN, "where it was");
            assert_eq!((f.pixel(18, 25), f.pixel(32, 25)), ([0, 0, 40, 255], [0, 0, 255, 255]));
        }
    }

    #[test]
    fn what_was_erased_from_a_glass_does_not_come_back_with_a_fill() {
        let (src, mut a) = (sources(), annot());
        // the glass shows the square twice as large; the stroke takes its right part out, beside the square itself
        let id = put(&mut a, Kind::Lens { at: (25.0, 25.0) }, Color(0, 0, 255), 14.0);
        rub(&mut a, &[(34.0, 18.0), (34.0, 32.0)], 6.0);
        assert_eq!(export(&a, &src).pixel(33, 25), WHITE);
        fill_page(&mut a, &src);
        let f = export(&a, &src);
        for (x, y) in (18..32).flat_map(|y| (32..36).map(move |x| (x, y))) {
            let p = f.pixel(x, y);
            assert!(p[1] >= 250, "({x}, {y}): {p:?}");
        }
        assert_eq!(a.doc.top_hit((25.0, 25.0)).filter(|i| *i == id), None);
    }

    #[test]
    fn a_censor_made_after_a_fill_hides_what_a_partly_covered_glass_enlarged() {
        let page = || vec![Source::from_frame(Rect::new(0, 0, 100, 100), Frame::filled(100, 100, BACK)).unwrap()];
        let every = Some(FRect { l: 0.0, t: 0.0, r: 100.0, b: 100.0 });
        for within in [None, every] {
            let shown = [sources(), page()].map(|src| {
                let mut a = annot();
                put(&mut a, Kind::Lens { at: (25.0, 25.0) }, Color(0, 0, 255), 16.0);
                // (over the glass's edge only: the glass stays below the fill)
                rub(&mut a, &[(41.0, 25.0)], 6.0);
                a.doc.color = Color(0, 255, 0);
                assert!(a.fill(&src, (2.5, 2.5), within));
                put(&mut a, Kind::Censor { r: SQUARE, mode: CensorMode::Solid }, Color(255, 0, 255), 1.0);
                export(&a, &src)
            });
            for (x, y) in (0..100).flat_map(|y| (0..100).map(move |x| (x, y))) {
                assert_eq!(shown[0].pixel(x, y), shown[1].pixel(x, y), "{within:?}: the square can be told at ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_fill_inside_a_partly_covered_glass_changes_nothing_and_is_no_step() {
        let (src, mut a) = (sources(), annot());
        put(&mut a, Kind::Lens { at: (60.0, 60.0) }, Color(0, 0, 255), 16.0);
        rub(&mut a, &[(76.0, 60.0)], 6.0);
        let (before, steps) = (a.doc.items.clone(), a.doc.undo_depth());
        a.doc.color = Color(0, 255, 0);
        assert!(!a.fill(&src, (58.0, 58.0), Some(FRect { l: 55.0, t: 55.0, r: 65.0, b: 65.0 })));
        assert_eq!((a.doc.items.clone(), a.doc.undo_depth()), (before, steps));
    }

    #[test]
    fn what_a_spotlight_dims_stays_dimmed_after_a_fill() {
        let (src, mut a) = (sources(), annot());
        put(&mut a, Kind::Spotlight(FRect { l: 60.0, t: 60.0, r: 90.0, b: 90.0 }), Color(0, 0, 0), 1.0);
        put(&mut a, Kind::line((15.0, 50.0), (45.0, 50.0)), Color(0, 0, 255), 3.0);
        rub(&mut a, &[(80.0, 10.0)], 6.0);
        put(&mut a, Kind::line((15.0, 70.0), (45.0, 70.0)), Color(0, 0, 255), 3.0);
        let before = export(&a, &src);
        assert_ne!(before.pixel(30, 50), before.pixel(30, 70), "one is dimmed");
        fill_page(&mut a, &src);
        let f = export(&a, &src);
        assert_eq!((f.pixel(30, 50), f.pixel(30, 70)), (before.pixel(30, 50), before.pixel(30, 70)));
    }

    #[test]
    fn the_arrows_between_markers_outlive_a_fill_and_erased_ones_stay_erased() {
        let drawn = |f: &Frame, x: std::ops::Range<u32>| x.filter(|x| { let p = f.pixel(*x, 70); p[0] > 200 && p[1] < 60 }).count();
        // a stroke far from everything, then one across the arrow from 1 to 2
        for (stroke, cut) in [([(60.0, 5.0), (70.0, 5.0)], false), ([(30.0, 60.0), (30.0, 80.0)], true)] {
            let (src, mut a) = (sources(), annot());
            a.doc.connect_steps = true;
            mark(&mut a, 1, 10.0);
            let two = mark(&mut a, 2, 50.0);
            rub(&mut a, &stroke, 6.0);
            mark(&mut a, 3, 90.0);
            fill_page(&mut a, &src);
            let f = export(&a, &src);
            assert!(drawn(&f, 57..83) > 10, "from 2 to 3 (cut: {cut})");
            assert!(drawn(&f, 17..43) > 5, "from 1 to 2 (cut: {cut})");
            if cut {
                all(&f, (28, 62, 32, 78), WHITE, "rubbed out");
            }
            assert_eq!(a.doc.top_hit((50.0, 70.0)).is_some(), !cut, "a marker with an arrow cut short is part of the picture");
            assert!(a.doc.item(two).is_some());
        }
    }

    #[test]
    fn a_box_dragged_up_and_left_is_filled_like_any_other() {
        let (src, mut a) = (sources(), annot());
        a.doc.tool = Tool::Fill;
        a.doc.color = Color(0, 255, 0);
        a.gesture.press(&mut a.doc, (70.0, 80.0), false);
        a.gesture.moved(&mut a.doc, (50.0, 55.0), false);
        let Done::Fill { from, within } = a.gesture.released(&mut a.doc, (50.0, 55.0), false) else { panic!() };
        assert_eq!((from, within), ((70.0, 80.0), Some(FRect { l: 50.0, t: 55.0, r: 70.0, b: 80.0 })));
        assert!(a.fill(&src, from, within));
        let f = export(&a, &src);
        all(&f, (50, 55, 70, 80), GREEN, "in the box");
        assert_eq!((f.pixel(49, 60), f.pixel(70, 60), f.pixel(60, 54), f.pixel(60, 80)), (BACK, BACK, BACK, BACK));
    }
}
