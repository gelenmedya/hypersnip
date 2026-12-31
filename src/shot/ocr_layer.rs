//! Selection state for the screenshot's non-exported OCR interaction layer.
use super::Ptr;
use crate::rect::Rect;
use crate::win::ocr::OcrWordBox;

#[derive(Default)]
pub struct LiveText {
    pub region: Option<Rect>,
    pub generation: u64,
    pub words: Vec<OcrWordBox>,
    anchor: Option<usize>,
    end: Option<usize>,
    dragging: bool,
}

impl LiveText {
    pub fn reset(&mut self, region: Rect) {
        self.generation = self.generation.wrapping_add(1);
        self.region = Some(region);
        self.words.clear();
        self.clear_selection();
    }

    pub fn clear_selection(&mut self) -> bool {
        let had = self.anchor.is_some();
        self.anchor = None;
        self.end = None;
        self.dragging = false;
        had
    }

    pub fn select_all(&mut self) {
        if !self.words.is_empty() { self.anchor = Some(0); self.end = Some(self.words.len() - 1); self.dragging = false; }
    }

    pub fn dragging(&self) -> bool { self.dragging }

    fn hit(&self, p: (f32, f32)) -> Option<usize> {
        self.words.iter().position(|w| p.0 >= w.x && p.0 <= w.x + w.width && p.1 >= w.y && p.1 <= w.y + w.height)
    }

    fn nearest(&self, p: (f32, f32)) -> Option<usize> {
        self.words.iter().enumerate().min_by(|(_, a), (_, b)| {
            let dist = |w: &OcrWordBox| {
                let dx = (w.x - p.0).max(p.0 - w.x - w.width).max(0.);
                let dy = (w.y - p.1).max(p.1 - w.y - w.height).max(0.);
                dx * dx + dy * dy
            };
            dist(a).total_cmp(&dist(b))
        }).map(|(i, _)| i)
    }

    pub fn pointer(&mut self, kind: Ptr, p: (f32, f32)) -> bool {
        match kind {
            Ptr::Down => {
                self.clear_selection();
                if let Some(i) = self.hit(p) {
                    self.anchor = Some(i);
                    self.end = Some(i);
                    self.dragging = true;
                    true
                } else { false }
            }
            Ptr::Move | Ptr::Up if self.dragging => {
                self.end = self.nearest(p);
                if kind == Ptr::Up { self.dragging = false; }
                true
            }
            _ => false,
        }
    }

    pub fn selected_words(&self) -> &[OcrWordBox] {
        match (self.anchor, self.end) {
            (Some(a), Some(b)) => self.words.get(a.min(b)..=a.max(b)).unwrap_or(&[]),
            _ => &[],
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let words = self.selected_words();
        if words.is_empty() { return None; }
        let mut out = String::new();
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                let prev = &words[i - 1];
                let overlap = (prev.y + prev.height).min(w.y + w.height) - prev.y.max(w.y);
                if overlap < prev.height.min(w.height) * 0.35 { out.push_str("\r\n"); }
                else { out.push(' '); }
            }
            out.push_str(&w.text);
        }
        Some(out)
    }
}
