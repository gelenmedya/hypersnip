//! What a text's source means, pure: which bytes are shown, in which style, and what each line is; and what the style shortcuts and
//! buttons do to the source. No pixels.
//!
//! The markdown is a small set: `**bold**`, `*italic*`, `~~struck~~`, `` `code` ``, `#`, `##`, `###` headers, `- ` bullets and `\`
//! before a sign to keep it. A sign counts only as a pair on one line, with no space just inside it and no letter or digit just
//! outside it, so that `5*3*2` or `snake_case` stay as typed.

use std::ops::Range;

/// How a stretch of a line is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// A markdown sign, shown dimmed while the text is typed.
    pub marker: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineKind {
    #[default]
    Plain,
    /// Level 1, 2 or 3.
    Header(u8),
    Bullet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Bytes of the source.
    pub range: Range<usize>,
    pub style: Style,
}

/// One line of the source (what stands between line breaks).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceLine {
    /// Without its line break.
    pub range: Range<usize>,
    pub kind: LineKind,
    /// What is shown of it, in order; hidden signs are left out.
    pub spans: Vec<Span>,
}

/// Every character as typed.
pub fn plain(source: &str) -> Vec<SourceLine> {
    let mut at = 0;
    source
        .split('\n')
        .map(|line| {
            let range = at..at + line.len();
            at = range.end + 1;
            let spans = if line.is_empty() { Vec::new() } else { vec![Span { range: range.clone(), style: Style::default() }] };
            SourceLine { range, kind: LineKind::Plain, spans }
        })
        .collect()
}

/// A button of the style strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Mark(Mark),
    /// A header of some level, or a bullet.
    Block(LineKind),
}

impl Button {
    /// The strip from left to right; a marker's label gets the first four.
    pub const ALL: [Button; 8] = [
        Button::Mark(Mark::Bold),
        Button::Mark(Mark::Italic),
        Button::Mark(Mark::Strike),
        Button::Mark(Mark::Code),
        Button::Block(LineKind::Header(1)),
        Button::Block(LineKind::Header(2)),
        Button::Block(LineKind::Header(3)),
        Button::Block(LineKind::Bullet),
    ];
}

/// An inline style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Strike,
    Code,
}

impl Mark {
    fn sign(self) -> &'static str {
        match self {
            Mark::Bold => "**",
            Mark::Italic => "*",
            Mark::Strike => "~~",
            Mark::Code => "`",
        }
    }

    fn on(self, s: Style) -> bool {
        match self {
            Mark::Bold => s.bold,
            Mark::Italic => s.italic,
            Mark::Strike => s.strike,
            Mark::Code => s.code,
        }
    }
}

/// A sign and where it stands, in bytes of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sign {
    at: usize,
    mark: Mark,
    opens: bool,
    closes: bool,
}

/// An opening and a closing sign that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pair {
    open: usize,
    close: usize,
    mark: Mark,
}

impl Pair {
    /// With its signs.
    fn outer(&self) -> Range<usize> {
        self.open..self.close + self.mark.sign().len()
    }

    fn inner(&self) -> Range<usize> {
        self.open + self.mark.sign().len()..self.close
    }
}

fn signs(line: &str) -> Vec<Sign> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if !matches!(c, b'*' | b'~' | b'`') {
            i += 1;
            continue;
        }
        let n = b[i..].iter().take_while(|&&x| x == c).count();
        let before = line[..i].chars().next_back();
        let after = line[i + n..].chars().next();
        let opens = !before.is_some_and(char::is_alphanumeric) && after.is_some_and(|c| !c.is_whitespace());
        let closes = !after.is_some_and(char::is_alphanumeric) && before.is_some_and(|c| !c.is_whitespace());
        let mut add = |at, mark| out.push(Sign { at, mark, opens, closes });
        match (c, n) {
            (b'*', 1) => add(i, Mark::Italic),
            (b'*', 2) => add(i, Mark::Bold),
            // (bold and italic at once; which of the two is outermost does not matter for what is shown)
            (b'*', 3) if opens => {
                add(i, Mark::Bold);
                add(i + 2, Mark::Italic);
            }
            (b'*', 3) => {
                add(i, Mark::Italic);
                add(i + 1, Mark::Bold);
            }
            (b'~', 2) => add(i, Mark::Strike),
            (b'`', 1) => add(i, Mark::Code),
            _ => {}
        }
        i += n;
    }
    out
}

/// The pairs among the signs, without those in `literal`. Code comes first: nothing inside it is a sign.
fn matched(signs: &[Sign], literal: &[usize]) -> Vec<Pair> {
    let usable = |s: &&Sign| !literal.contains(&s.at);
    let mut pairs: Vec<Pair> = Vec::new();
    let mut open: Option<usize> = None;
    for s in signs.iter().filter(usable).filter(|s| s.mark == Mark::Code) {
        match open {
            Some(o) if s.closes && s.at > o + 1 => {
                pairs.push(Pair { open: o, close: s.at, mark: Mark::Code });
                open = None;
            }
            _ if s.opens => open = open.or(Some(s.at)),
            _ => {}
        }
    }
    let in_code = |at: usize| pairs.iter().any(|p| p.outer().contains(&at));
    let mut stack: Vec<Sign> = Vec::new();
    let mut found = Vec::new();
    for s in signs.iter().filter(usable).filter(|s| s.mark != Mark::Code && !in_code(s.at)) {
        let partner = s.closes.then(|| stack.iter().rposition(|o| o.mark == s.mark && s.at > o.at + o.mark.sign().len())).flatten();
        match partner {
            Some(ix) => {
                found.push(Pair { open: stack[ix].at, close: s.at, mark: s.mark });
                // (what was opened in between and not closed stays text: pairs do not cross)
                stack.truncate(ix);
            }
            None if s.opens => stack.push(*s),
            None => {}
        }
    }
    pairs.extend(found);
    pairs
}

/// The pairs of a line and the backslashes that keep a sign from counting (each hidden).
fn pairs_of(line: &str) -> (Vec<Pair>, Vec<usize>) {
    let signs = signs(line);
    let (mut literal, mut hidden) = (Vec::new(), Vec::new());
    let escaped = |at: usize| at > 0 && line.as_bytes()[at - 1] == b'\\';
    loop {
        let pairs = matched(&signs, &literal);
        let found: Vec<usize> = pairs.iter().flat_map(|p| [p.open, p.close]).filter(|&at| escaped(at)).collect();
        if found.is_empty() {
            return (pairs, hidden);
        }
        hidden.extend(found.iter().map(|at| at - 1));
        literal.extend(found);
    }
}

/// The header or bullet sign a line starts with: its kind and length.
fn block_sign(line: &str) -> Option<(LineKind, usize)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=3).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Some((LineKind::Header(hashes as u8), hashes + 1));
    }
    line.starts_with("- ").then_some((LineKind::Bullet, 2))
}

/// Per byte of the line: its style; and whether it is a sign that a finished text does not show.
fn styles(line: &str, blocks: bool) -> (LineKind, Vec<Style>) {
    let mut out = vec![Style::default(); line.len()];
    let mut kind = LineKind::Plain;
    let sign = |out: &mut [Style], r: Range<usize>| out[r].fill(Style { marker: true, ..Style::default() });
    let mut start = 0;
    let (pairs, hidden) = pairs_of(line);
    for p in &pairs {
        for s in &mut out[p.inner()] {
            match p.mark {
                Mark::Bold => s.bold = true,
                Mark::Italic => s.italic = true,
                Mark::Strike => s.strike = true,
                Mark::Code => s.code = true,
            }
        }
    }
    for p in &pairs {
        let n = p.mark.sign().len();
        sign(&mut out, p.open..p.open + n);
        sign(&mut out, p.close..p.close + n);
    }
    for at in hidden {
        sign(&mut out, at..at + 1);
    }
    if blocks {
        // (a sign alone, with nothing after it, is still just text)
        if let Some((k, n)) = block_sign(line).filter(|(_, n)| !line[*n..].trim().is_empty()) {
            (kind, start) = (k, n);
        } else if line.strip_prefix('\\').and_then(block_sign).is_some_and(|(_, n)| !line[n + 1..].trim().is_empty()) {
            sign(&mut out, 0..1);
        }
    }
    sign(&mut out, 0..start);
    (kind, out)
}

/// The source as markdown. `typing`: the signs are kept, marked to be dimmed. `blocks`: headers and bullets count (not in a
/// marker's label).
pub fn parse(source: &str, typing: bool, blocks: bool) -> Vec<SourceLine> {
    let mut lines = plain(source);
    for l in &mut lines {
        let text = &source[l.range.clone()];
        let (kind, styles) = styles(text, blocks);
        l.kind = kind;
        l.spans.clear();
        for (i, c) in text.char_indices() {
            let style = styles[i];
            if style.marker && !typing {
                continue;
            }
            let r = l.range.start + i..l.range.start + i + c.len_utf8();
            match l.spans.last_mut() {
                Some(s) if s.style == style && s.range.end == r.start => s.range.end = r.end,
                _ => l.spans.push(Span { range: r, style }),
            }
        }
    }
    lines
}

// ---- the shortcuts and buttons -------------------------------------------------------------------------------------------------

/// A change of the source with the caret and selection kept on their characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
}

/// One line of the source with what is known about it.
struct Line<'a> {
    at: usize,
    text: &'a str,
    pairs: Vec<Pair>,
    styles: Vec<Style>,
}

fn line_of<'a>(source: &'a str, at: usize, blocks: bool) -> Line<'a> {
    let text = source[at..].split('\n').next().unwrap_or("");
    Line { at, text, pairs: pairs_of(text).0, styles: styles(text, blocks).1 }
}

/// The lines the caret or selection touches (`sel` from its first to its last byte).
fn touched<'a>(source: &'a str, sel: &Range<usize>, blocks: bool) -> Vec<Line<'a>> {
    let first = source[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let mut out = vec![line_of(source, first, blocks)];
    loop {
        let next = out.last().map_or(0, |l| l.at + l.text.len() + 1);
        // (a selection that ends right after a line break does not reach into the next line)
        if next >= sel.end || next > source.len() {
            return out;
        }
        out.push(line_of(source, next, blocks));
    }
}

impl Line<'_> {
    fn letter(&self, i: usize) -> bool {
        !self.styles[i].marker && !self.text[i..].starts_with(char::is_whitespace)
    }

    /// The selection's part of this line (in the line's bytes), without outer spaces, widened to whole words; with nothing selected,
    /// the word around the caret.
    fn words(&self, sel: &Range<usize>) -> Option<Range<usize>> {
        let len = self.text.len();
        let (mut a, mut b) = (sel.start.saturating_sub(self.at).min(len), sel.end.saturating_sub(self.at).min(len));
        let starts: Vec<usize> = self.text.char_indices().map(|(i, _)| i).collect();
        if !sel.is_empty() {
            a = starts.iter().copied().find(|&i| i >= a && i < b && self.letter(i))?;
            b = starts.iter().copied().rfind(|&i| i < b && self.letter(i)).map(|i| i + self.text[i..].chars().next().map_or(0, char::len_utf8))?;
        }
        let before = starts.iter().copied().filter(|&i| i < a).rev().take_while(|&i| self.letter(i)).last();
        let after = starts.iter().copied().filter(|&i| i >= b).take_while(|&i| self.letter(i)).last();
        a = before.unwrap_or(a);
        b = after.map_or(b, |i| i + self.text[i..].chars().next().map_or(0, char::len_utf8));
        (a < b).then_some(a..b)
    }

    /// Whether every letter of `r` has the style.
    fn styled(&self, r: &Range<usize>, mark: Mark) -> bool {
        let mut letters = self.text[r.clone()].char_indices().map(|(i, _)| r.start + i).filter(|&i| self.letter(i)).peekable();
        letters.peek().is_some() && letters.all(|i| mark.on(self.styles[i]))
    }
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Whether pressing the style would remove it: the whole selection, or the word around the caret, has it.
pub fn has_mark(source: &str, anchor: usize, caret: usize, mark: Mark, blocks: bool) -> bool {
    let sel = anchor.min(caret)..anchor.max(caret);
    let parts: Vec<(Line, Range<usize>)> = touched(source, &sel, blocks).into_iter().filter_map(|l| l.words(&sel).map(|r| (l, r))).collect();
    // (the selection itself, not the words it was widened to, must have the style)
    !parts.is_empty()
        && parts.iter().all(|(l, words)| {
            let own = sel.start.saturating_sub(l.at)..sel.end.saturating_sub(l.at).min(l.text.len());
            l.styled(if sel.is_empty() { words } else { &own }, mark)
        })
}

/// Bytes to take out or put in, by source position.
struct Splice {
    at: usize,
    remove: usize,
    insert: &'static str,
}

/// Applies the splices. The second value maps an old position: `after` says whether it moves behind what is put in right at it.
fn splice(source: &str, mut splices: Vec<Splice>) -> (String, impl Fn(usize, bool) -> usize) {
    // (at one place the removal goes first; the order of equal insertions is kept)
    splices.sort_by_key(|s| (s.at, s.remove == 0));
    let mut out = String::with_capacity(source.len());
    let mut done = 0;
    for s in &splices {
        out.push_str(&source[done..s.at.max(done)]);
        out.push_str(s.insert);
        done = (s.at + s.remove).max(done);
    }
    out.push_str(&source[done..]);
    let map = move |p: usize, after: bool| {
        let mut to = p as isize;
        for s in &splices {
            if s.remove > 0 && s.at < p {
                to -= s.remove.min(p - s.at) as isize;
            }
            if !s.insert.is_empty() && (s.at < p || (s.at == p && after)) {
                to += s.insert.len() as isize;
            }
        }
        to.max(0) as usize
    };
    (out, map)
}

/// Ctrl+B and the like, and the inline buttons: takes the style off the selected words (or the word around the caret) where all of
/// them have it, else puts it around them, line by line. With nothing selected and no style there, an empty pair with the caret
/// inside (or the empty pair around the caret goes again).
pub fn toggle_mark(source: &str, anchor: usize, caret: usize, mark: Mark, blocks: bool) -> Change {
    let sel = anchor.min(caret)..anchor.max(caret);
    let sign = mark.sign();
    let n = sign.len();
    let remove = has_mark(source, anchor, caret, mark, blocks);
    if sel.is_empty() && !remove {
        let around = source[..caret].ends_with(sign) && source[caret..].starts_with(sign);
        let (text, caret) = if around {
            (format!("{}{}", &source[..caret - n], &source[caret + n..]), caret - n)
        } else {
            (format!("{}{sign}{sign}{}", &source[..caret], &source[caret..]), caret + n)
        };
        return Change { text, anchor: caret, caret };
    }
    let mut splices = Vec::new();
    // (what ends up styled or unstyled, in old positions: the new selection)
    let mut span: Option<Range<usize>> = None;
    for line in touched(source, &sel, blocks) {
        let Some(mut r) = line.words(&sel) else { continue };
        // pairs of another kind that the words reach only half into are taken whole, so that pairs never cross; and code whole in
        // any case, since signs inside it do not count
        loop {
            let grown = line.pairs.iter().filter(|p| p.mark != mark).fold(r.clone(), |r, p| {
                let outer = p.outer();
                let half = overlap(&r, &outer) && (r.contains(&p.open) != r.contains(&p.close));
                let code = p.mark == Mark::Code && mark != Mark::Code && overlap(&r, &outer);
                if half || code { r.start.min(outer.start)..r.end.max(outer.end) } else { r }
            });
            if grown == r {
                break;
            }
            r = grown;
        }
        // the pairs of this kind that are there go; what of them lies outside the words keeps the style
        let found: Vec<Pair> = line.pairs.iter().filter(|p| p.mark == mark && overlap(&r, &p.outer())).copied().collect();
        for p in found {
            splices.push(Splice { at: line.at + p.open, remove: n, insert: "" });
            splices.push(Splice { at: line.at + p.close, remove: n, insert: "" });
            let inner = p.inner();
            if !remove {
                r = r.start.min(inner.start)..r.end.max(inner.end);
                continue;
            }
            for rest in [inner.start..r.start.max(inner.start), r.end.min(inner.end)..inner.end] {
                let part = &line.text[rest.clone()];
                if part.trim().is_empty() {
                    continue;
                }
                let from = rest.start + (part.len() - part.trim_start().len());
                let to = rest.start + part.trim_end().len();
                splices.push(Splice { at: line.at + from, remove: 0, insert: sign });
                splices.push(Splice { at: line.at + to, remove: 0, insert: sign });
            }
        }
        let r = line.at + r.start..line.at + r.end;
        if !remove {
            splices.push(Splice { at: r.start, remove: 0, insert: sign });
            splices.push(Splice { at: r.end, remove: 0, insert: sign });
        }
        span = Some(span.map_or(r.clone(), |s| s.start..r.end));
    }
    let (text, map) = splice(source, splices);
    if sel.is_empty() {
        let caret = map(caret, false);
        return Change { text, anchor: caret, caret };
    }
    let Some(span) = span else { return Change { text, anchor: map(anchor, false), caret: map(caret, false) } };
    // (behind an opening sign, before a closing one)
    let (a, b) = (map(span.start, true), map(span.end, false));
    let (anchor, caret) = if anchor <= caret { (a, b) } else { (b, a) };
    Change { text, anchor, caret }
}

/// Whether every touched line already starts with this sign.
pub fn has_block(source: &str, anchor: usize, caret: usize, kind: LineKind) -> bool {
    touched(source, &(anchor.min(caret)..anchor.max(caret)), true).iter().all(|l| block_sign(l.text).is_some_and(|(k, _)| k == kind))
}

/// The header and bullet buttons: the sign on every touched line, in place of one already there; gone when they all have it.
pub fn toggle_block(source: &str, anchor: usize, caret: usize, kind: LineKind) -> Change {
    let remove = has_block(source, anchor, caret, kind);
    let sign = match kind {
        _ if remove => "",
        LineKind::Header(1) => "# ",
        LineKind::Header(2) => "## ",
        LineKind::Header(_) => "### ",
        LineKind::Bullet => "- ",
        LineKind::Plain => "",
    };
    let mut splices = Vec::new();
    for l in touched(source, &(anchor.min(caret)..anchor.max(caret)), true) {
        let old = block_sign(l.text).map_or(0, |(_, n)| n);
        splices.push(Splice { at: l.at, remove: old, insert: "" });
        splices.push(Splice { at: l.at, remove: 0, insert: sign });
    }
    // (a position inside or before an old sign lands behind the new one)
    let old_end = |p: usize| {
        let at = source[..p].rfind('\n').map_or(0, |i| i + 1);
        let n = block_sign(source[at..].split('\n').next().unwrap_or("")).map_or(0, |(_, n)| n);
        p.max(at + n)
    };
    let (anchor, caret) = (old_end(anchor), old_end(caret));
    let (text, map) = splice(source, splices);
    Change { anchor: map(anchor, true), caret: map(caret, true), text }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shown text with every styled stretch in brackets: b, i, s, c.
    fn shown(source: &str, typing: bool) -> String {
        let mut out = Vec::new();
        for l in parse(source, typing, true) {
            let mut s = match l.kind {
                LineKind::Plain => String::new(),
                LineKind::Header(n) => format!("H{n}:"),
                LineKind::Bullet => "*:".into(),
            };
            for span in l.spans {
                let st = span.style;
                let tag: String = [(st.bold, 'b'), (st.italic, 'i'), (st.strike, 's'), (st.code, 'c'), (st.marker, 'm')].iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect();
                let text = &source[span.range];
                if tag.is_empty() { s += text } else { s += &format!("[{tag} {text}]") }
            }
            out.push(s);
        }
        out.join("\n")
    }

    #[test]
    fn inline_styles_combine_and_signs_inside_code_stay() {
        assert_eq!(shown("~~old name~~ **new name**", false), "[s old name] [b new name]");
        assert_eq!(shown("~~**gone**~~", false), "[bs gone]");
        assert_eq!(shown("***both*** *one*", false), "[bi both] [i one]");
        assert_eq!(shown("`a ** b ** c`", false), "[c a ** b ** c]");
        assert_eq!(shown("**a\nb**", false), "**a\nb**", "a pair is on one line");
    }

    #[test]
    fn headers_and_bullets() {
        assert_eq!(shown("# One\n## Two\n### Three\nfour", false), "H1:One\nH2:Two\nH3:Three\nfour");
        for plain in ["#3", "C# code", "#### four", "# ", "- "] {
            assert_eq!(shown(plain, false), plain);
        }
        assert_eq!(shown("- **milk**", false), "*:[b milk]");
        assert_eq!(parse("# **Save**", false, false)[0].kind, LineKind::Plain, "a label takes no header");
    }

    #[test]
    fn ordinary_signs_stay_literal() {
        for plain in ["snake_case_name", "5 * 3 * 2", "5*3*2", "**open", "C:\\temp\\new", "a * b", "** x **", "a`b`c", "\\x"] {
            assert_eq!(shown(plain, false), plain, "{plain}");
        }
        assert_eq!(shown("\\# 3", false), "# 3");
        assert_eq!(shown("\\*not*", false), "*not*");
        assert_eq!(shown("\\*not\\*", false), "*not*");
    }

    #[test]
    fn while_typing_the_signs_stay_and_are_marked() {
        assert_eq!(shown("**done*", true), "**done*");
        assert_eq!(shown("**done**", true), "[m **][b done][m **]");
    }

    /// `|` marks the caret, `<` and `>` a selection.
    fn case(marked: &str) -> (String, usize, usize) {
        let mut text = String::new();
        let (mut anchor, mut caret) = (0, 0);
        for c in marked.chars() {
            match c {
                '|' => (anchor, caret) = (text.len(), text.len()),
                '<' => anchor = text.len(),
                '>' => caret = text.len(),
                c => text.push(c),
            }
        }
        (text, anchor, caret)
    }

    fn marked(c: Change) -> String {
        let mut s = c.text;
        if c.anchor == c.caret {
            s.insert(c.caret, '|');
        } else {
            let (a, b) = (c.anchor.min(c.caret), c.anchor.max(c.caret));
            s.insert(b, '>');
            s.insert(a, '<');
        }
        s
    }

    fn mark(before: &str, m: Mark) -> String {
        let (t, a, c) = case(before);
        marked(toggle_mark(&t, a, c, m, true))
    }

    #[test]
    fn the_shortcuts() {
        assert_eq!(mark("**two wo|rds**", Mark::Bold), "**two** wo|rds");
        assert_eq!(mark("a <new> b", Mark::Bold), "a **<new>** b");
        assert_eq!(mark("a **<new>** b", Mark::Bold), "a <new> b");
        assert_eq!(mark("re<new>ed", Mark::Bold), "**<renewed>**");
        assert_eq!(mark("a <new >name", Mark::Bold), "a **<new>** name");
        assert_eq!(mark("<one\ntwo>", Mark::Bold), "**<one**\n**two>**");
        assert_eq!(mark("x |", Mark::Bold), "x **|**");
        assert_eq!(mark("x **|**", Mark::Bold), "x |");
        assert_eq!(mark("<**two** words>", Mark::Bold), "**<two words>**");
        assert_eq!(mark("**<bold>**", Mark::Italic), "***<bold>***");
        assert_eq!(mark("***<both>***", Mark::Italic), "**<both>**");
        assert_eq!(mark("*a <b* c>", Mark::Bold), "**<*a b* c>**");
        assert_eq!(mark("`ab <cd>`", Mark::Bold), "**<`ab cd`>**");
        assert_eq!(mark("# <Title>", Mark::Strike), "# ~~<Title>~~");
        assert_eq!(mark("say <it>", Mark::Code), "say `<it>`");
        assert_eq!(mark("**one <two> three**", Mark::Bold), "**one** <two> **three**");
    }

    #[test]
    fn lit_means_pressing_would_remove_it() {
        let lit = |s: &str| {
            let (t, a, c) = case(s);
            has_mark(&t, a, c, Mark::Bold, true)
        };
        assert!(lit("**bo|ld**") && lit("**<bold>** x") && !lit("**<one** and **two>**"));
        assert!(!lit("pla|in") && !lit("**<a** b>") && !lit("x |"));
    }

    #[test]
    fn header_and_bullet_buttons() {
        let block = |s: &str, k| {
            let (t, a, c) = case(s);
            marked(toggle_block(&t, a, c, k))
        };
        assert_eq!(block("# Ti|tle", LineKind::Header(2)), "## Ti|tle");
        assert_eq!(block("- mi|lk", LineKind::Bullet), "mi|lk");
        assert_eq!(block("mi|lk", LineKind::Bullet), "- mi|lk");
        assert_eq!(block("|", LineKind::Bullet), "- |");
        assert_eq!(block("<a\n\nb>", LineKind::Bullet), "- <a\n- \n- b>", "every touched line");
        assert_eq!(block("<- a\n## b>", LineKind::Bullet), "- <a\n- b>");
        assert!(has_block("- a\n- b", 0, 7, LineKind::Bullet) && !has_block("- a\nb", 0, 5, LineKind::Bullet));
    }
}
