//! The text being typed, pure: the source string, the caret, the other end of the selection and the typing's own history. It knows
//! nothing of styles or pixels. Positions are byte offsets in the source, always on the border of a visible character (a grapheme), so
//! an emoji made of several code points is stepped over and deleted as one.
//!
//! History: characters typed in a row are one step. The run ends when the caret moves, when something is pasted or deleted, and when a
//! new word begins.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// How many steps a typing session can go back.
const HISTORY: usize = 200;

#[derive(Clone, Debug, PartialEq)]
struct State {
    text: String,
    caret: usize,
    anchor: usize,
}

#[derive(Clone, Debug)]
pub struct Editor {
    now: State,
    /// A marker's label: no line breaks.
    single_line: bool,
    undo: Vec<State>,
    redo: Vec<State>,
    /// The next typed character belongs to the step before it.
    joining: bool,
}

impl Editor {
    /// The text is opened with the caret at its end.
    pub fn new(text: &str, single_line: bool) -> Editor {
        let end = text.len();
        Editor { now: State { text: text.to_string(), caret: end, anchor: end }, single_line, undo: Vec::new(), redo: Vec::new(), joining: false }
    }

    pub fn text(&self) -> &str {
        &self.now.text
    }

    pub fn caret(&self) -> usize {
        self.now.caret
    }

    /// The selected bytes; empty (at the caret) when nothing is selected.
    pub fn selection(&self) -> Range<usize> {
        self.now.caret.min(self.now.anchor)..self.now.caret.max(self.now.anchor)
    }

    pub fn selected(&self) -> &str {
        &self.now.text[self.selection()]
    }

    pub fn single_line(&self) -> bool {
        self.single_line
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // ---- moving

    /// The caret goes to `at` (moved back to the border of a visible character); with `extend` the other end of the selection stays.
    pub fn set_caret(&mut self, at: usize, extend: bool) {
        self.now.caret = self.border_at_or_before(at);
        if !extend {
            self.now.anchor = self.now.caret;
        }
        self.joining = false;
    }

    /// One visible character or one word to the left. Without `extend` a selection ends at its start.
    pub fn left(&mut self, word: bool, extend: bool) {
        let sel = self.selection();
        let to = if !extend && !sel.is_empty() && !word {
            sel.start
        } else if word {
            self.word_before(self.now.caret)
        } else {
            self.char_before(self.now.caret)
        };
        self.set_caret(to, extend);
    }

    pub fn right(&mut self, word: bool, extend: bool) {
        let sel = self.selection();
        let to = if !extend && !sel.is_empty() && !word {
            sel.end
        } else if word {
            self.word_after(self.now.caret)
        } else {
            self.char_after(self.now.caret)
        };
        self.set_caret(to, extend);
    }

    pub fn caret_to_start(&mut self, extend: bool) {
        self.set_caret(0, extend);
    }

    pub fn caret_to_end(&mut self, extend: bool) {
        self.set_caret(self.now.text.len(), extend);
    }

    pub fn select_all(&mut self) {
        self.now.anchor = 0;
        self.now.caret = self.now.text.len();
        self.joining = false;
    }

    /// The word (or the run of spaces or signs) at `at`, as a double click takes it.
    pub fn select_word(&mut self, at: usize) {
        let at = self.border_at_or_before(at);
        let word = self.now.text.split_word_bound_indices().map(|(i, w)| i..i + w.len()).find(|r| at < r.end);
        let r = word.unwrap_or_else(|| {
            let last = self.now.text.split_word_bound_indices().next_back();
            last.map_or(0..0, |(i, w)| i..i + w.len())
        });
        self.now.anchor = r.start;
        self.now.caret = r.end;
        self.joining = false;
    }

    // ---- changing

    /// Typed characters: over the selection, else at the caret. False when nothing of `s` can be put in.
    pub fn type_text(&mut self, s: &str) -> bool {
        let s = self.clean(s);
        if s.is_empty() {
            return false;
        }
        let sel = self.selection();
        let blank = s.chars().all(char::is_whitespace);
        // (a new word: a letter after a space)
        let new_word = !blank && self.now.text[..sel.start].chars().next_back().is_some_and(char::is_whitespace);
        let join = self.joining && sel.is_empty() && !new_word;
        self.change(sel, &s, join);
        self.joining = true;
        true
    }

    /// Pasted text: its own step.
    pub fn paste(&mut self, s: &str) -> bool {
        let s = self.clean(s);
        if s.is_empty() {
            return false;
        }
        self.change(self.selection(), &s, false);
        true
    }

    /// Backspace: the selection, else the character or word before the caret.
    pub fn delete_back(&mut self, word: bool) -> bool {
        let mut r = self.selection();
        if r.is_empty() {
            r.start = if word { self.word_before(r.end) } else { self.char_before(r.end) };
        }
        self.remove(r)
    }

    /// Delete: the selection, else the character or word after the caret.
    pub fn delete_forward(&mut self, word: bool) -> bool {
        let mut r = self.selection();
        if r.is_empty() {
            r.end = if word { self.word_after(r.start) } else { self.char_after(r.start) };
        }
        self.remove(r)
    }

    /// The whole text is replaced as one step (a style switched on or off), with the selection the change leaves.
    pub fn replace(&mut self, text: String, anchor: usize, caret: usize) {
        self.remember();
        self.now.text = text;
        self.now.anchor = self.border_at_or_before(anchor);
        self.now.caret = self.border_at_or_before(caret);
        self.joining = false;
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.now, prev));
        self.joining = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.now, next));
        self.joining = false;
        true
    }

    // ---- within

    fn clean(&self, s: &str) -> String {
        s.chars().filter(|c| !c.is_control() || (!self.single_line && *c == '\n')).collect()
    }

    fn remember(&mut self) {
        self.undo.push(self.now.clone());
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn change(&mut self, r: Range<usize>, s: &str, join: bool) {
        if !join {
            self.remember();
        }
        let end = r.start + s.len();
        self.now.text.replace_range(r, s);
        // (a typed accent can join the character before it: the caret goes past the whole of it)
        let end = self.border_at_or_after(end);
        self.now.caret = end;
        self.now.anchor = end;
        self.joining = false;
    }

    fn remove(&mut self, r: Range<usize>) -> bool {
        if r.is_empty() {
            return false;
        }
        self.change(r, "", false);
        true
    }

    fn borders(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.now.text.grapheme_indices(true).map(|(i, _)| i).chain(std::iter::once(self.now.text.len()))
    }

    fn border_at_or_before(&self, at: usize) -> usize {
        self.borders().rev().find(|&b| b <= at).unwrap_or(0)
    }

    fn border_at_or_after(&self, at: usize) -> usize {
        self.borders().find(|&b| b >= at).unwrap_or(self.now.text.len())
    }

    fn char_before(&self, at: usize) -> usize {
        self.borders().rev().find(|&b| b < at).unwrap_or(0)
    }

    fn char_after(&self, at: usize) -> usize {
        self.borders().find(|&b| b > at).unwrap_or(self.now.text.len())
    }

    /// Where the words begin, as Ctrl+arrows stop in Windows text fields: every run of letters or signs, not the spaces.
    fn word_starts(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        let words: Vec<usize> = self.now.text.split_word_bound_indices().filter(|(_, w)| *w == "\n" || !w.chars().all(char::is_whitespace)).map(|(i, _)| i).collect();
        words.into_iter()
    }

    fn word_before(&self, at: usize) -> usize {
        self.word_starts().rev().find(|&b| b < at).unwrap_or(0)
    }

    fn word_after(&self, at: usize) -> usize {
        self.word_starts().find(|&b| b > at).unwrap_or(self.now.text.len())
    }
}

#[cfg(test)]
mod tests {
    use super::Editor;

    fn at(text: &str, caret: usize) -> Editor {
        let mut e = Editor::new(text, false);
        e.set_caret(caret, false);
        e
    }

    #[test]
    fn typing_goes_in_at_the_caret_and_replaces_a_selection() {
        let mut e = at("one three", 4);
        assert!(e.type_text("two "));
        assert_eq!((e.text(), e.caret()), ("one two three", 8));
        let mut e = at("the old text", 4);
        e.set_caret(7, true);
        assert_eq!(e.selected(), "old");
        e.type_text("n");
        assert_eq!((e.text(), e.selection()), ("the n text", 5..5));
    }

    #[test]
    fn an_emoji_of_several_code_points_and_a_combining_accent_are_one_character() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let mut e = Editor::new(&format!("a{family}"), false);
        e.left(false, false);
        assert_eq!(e.caret(), 1);
        e.right(false, false);
        assert!(e.delete_back(false));
        assert_eq!(e.text(), "a");
        let mut e = Editor::new("e\u{301}x", false);
        e.left(false, false);
        e.left(false, false);
        assert_eq!(e.caret(), 0);
        assert!(e.delete_forward(false));
        assert_eq!(e.text(), "x");
        // a combining mark typed after its letter leaves the caret behind both
        let mut e = Editor::new("e", false);
        e.type_text("\u{301}");
        assert_eq!(e.caret(), e.text().len());
    }

    #[test]
    fn words_are_stepped_over_and_deleted_as_windows_does() {
        let mut e = Editor::new("one, two  three", false);
        e.left(true, false);
        assert_eq!(e.caret(), 10);
        e.left(true, false);
        assert_eq!(e.caret(), 5);
        e.left(true, false);
        assert_eq!(e.caret(), 3, "the comma is a stop of its own");
        e.right(true, false);
        assert_eq!(e.caret(), 5);
        assert!(e.delete_forward(true));
        assert_eq!(e.text(), "one, three");
        assert!(e.delete_back(true));
        assert_eq!(e.text(), "onethree");
    }

    #[test]
    fn leaving_a_selection_goes_to_its_end_on_that_side() {
        let mut e = at("abcdef", 2);
        e.set_caret(5, true);
        e.left(false, false);
        assert_eq!((e.caret(), e.selection()), (2, 2..2));
        e.set_caret(5, true);
        e.right(false, false);
        assert_eq!(e.selection(), 5..5);
        e.select_all();
        assert_eq!(e.selected(), "abcdef");
        e.caret_to_start(false);
        e.caret_to_end(true);
        assert_eq!(e.selection(), 0..6);
    }

    #[test]
    fn delete_at_the_end_and_backspace_at_the_start_change_nothing() {
        let mut e = Editor::new("ab", false);
        assert!(!e.delete_forward(false));
        assert!(!e.delete_forward(true));
        e.caret_to_start(false);
        assert!(!e.delete_back(false));
        assert_eq!(e.text(), "ab");
        assert!(!e.can_undo());
    }

    #[test]
    fn a_double_click_takes_the_word_under_it() {
        let mut e = Editor::new("the old text", false);
        e.select_word(5);
        assert_eq!(e.selected(), "old");
        e.select_word(12);
        assert_eq!(e.selected(), "text");
        let mut e = Editor::new("", false);
        e.select_word(0);
        assert_eq!(e.selection(), 0..0);
    }

    #[test]
    fn a_label_takes_no_line_break_and_no_text_takes_control_characters() {
        let mut e = Editor::new("", true);
        assert!(e.type_text("a\nb\u{1}"));
        assert_eq!(e.text(), "ab");
        assert!(!e.type_text("\n"));
        let mut e = Editor::new("", false);
        e.type_text("a\nb\u{1}");
        assert_eq!(e.text(), "a\nb");
    }

    #[test]
    fn typing_in_a_row_is_one_step_and_a_new_word_another() {
        let mut e = Editor::new("", false);
        for c in ["a", "b", " ", "c", "d"] {
            e.type_text(c);
        }
        assert_eq!(e.text(), "ab cd");
        assert!(e.undo());
        assert_eq!(e.text(), "ab ");
        assert!(e.undo());
        assert_eq!(e.text(), "");
        assert!(!e.undo(), "nothing left");
        assert!(e.redo());
        assert!(e.redo());
        assert_eq!((e.text(), e.caret()), ("ab cd", 5));
        assert!(!e.redo());
    }

    #[test]
    fn a_paste_a_deletion_and_a_moved_caret_end_the_run() {
        let mut e = Editor::new("", false);
        e.type_text("abc");
        e.paste("def");
        assert!(e.undo());
        assert_eq!(e.text(), "abc");
        e.redo();
        e.delete_back(false);
        e.type_text("x");
        e.undo();
        assert_eq!(e.text(), "abcde");
        e.undo();
        assert_eq!(e.text(), "abcdef");
        let mut e = Editor::new("", false);
        e.type_text("a");
        e.left(false, false);
        e.type_text("b");
        e.undo();
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn a_new_change_drops_what_was_undone() {
        let mut e = Editor::new("", false);
        e.type_text("a");
        e.undo();
        assert!(e.can_redo());
        e.type_text("b");
        assert!(!e.can_redo());
    }
}
