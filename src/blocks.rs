//! What stands on the pages, as blocks in reading order: headings, paragraphs, lists, tables.
//!
//! Each page is read on its own (`page`: words, lines, columns, order); then
//! the whole document says what the pieces are: what repeats from page to page
//! is a header or footer, what is set larger than usual a heading, and lines
//! that go together make a paragraph, also across columns and pages.

mod page;
mod text;

use crate::layout::{Char, Gap, Layout};
use page::{Line, Sheet, BOLD, ITALIC, MONO};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Title,
    Heading,
    Paragraph,
    ListItem,
    Table,
    Caption,
    Footnote,
    Header,
    Footer,
    Code,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Title => "title",
            Kind::Heading => "heading",
            Kind::Paragraph => "paragraph",
            Kind::ListItem => "list_item",
            Kind::Table => "table",
            Kind::Caption => "caption",
            Kind::Footnote => "footnote",
            Kind::Header => "header",
            Kind::Footer => "footer",
            Kind::Code => "code",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sentence {
    pub text: String,
    pub bbox: [f32; 4],
}

/// A part of the text of a block that is bold, italic or a link.
#[derive(Clone, Debug)]
pub struct Mark {
    /// Bytes of `Block::text`.
    pub from: usize,
    pub to: usize,
    pub bold: bool,
    pub italic: bool,
    pub link: String,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: Kind,
    /// Of a heading (1 is the highest) or of a list item (1 is the outermost); else 0.
    pub level: u8,
    /// From 0.
    pub page: usize,
    pub bbox: [f32; 4],
    pub text: String,
    /// "•", "3." and so on, for list items.
    pub marker: String,
    pub sentences: Vec<Sentence>,
    /// Of a table, by row and column.
    pub rows: Vec<Vec<String>>,
    /// How many rows at the top are headings.
    pub header: usize,
    /// Of a table, if it has one.
    pub caption: String,
    pub marks: Vec<Mark>,
}

impl Block {
    fn new(kind: Kind, page: usize, bbox: [f32; 4]) -> Block {
        Block { kind, level: 0, page, bbox, text: String::new(), marker: String::new(), sentences: Vec::new(), rows: Vec::new(), header: 0, caption: String::new(), marks: Vec::new() }
    }
}

/// The tables of one page, those without a caption too.
pub(crate) fn page_tables(p: &crate::layout::Page, under: bool) -> Vec<crate::table::Table> {
    let s = page::sheet(p, &[], &HashMap::new(), 0, under);
    let mut tables = s.tables;
    if let Some((a, width, height)) = s.turn {
        for t in &mut tables {
            turn_back(&mut t.bbox, a, width, height);
            t.cells.iter_mut().for_each(|c| turn_back(&mut c.bbox, a, width, height));
        }
    }
    tables
}

/// A box of a page read turned, as a box of the page.
fn turn_back(r: &mut [f32; 4], a: i16, width: f32, height: f32) {
    let f = |x: f32, y: f32| if a == 90 { (y, height - x) } else { (width - y, x) };
    let ((a, c), (d, e)) = (f(r[0], r[1]), f(r[2], r[3]));
    *r = [a.min(d), c.min(e), a.max(d), c.max(e)];
}

/// Does a cell hold nothing but the marker of a list item?
pub(crate) fn is_marker(t: &str) -> bool {
    text::marker(t).is_some()
}

/// Lines read from the picture of a page (OCR) take the place of its characters.
/// One line of print per row, tab separated: page from 0, x0, y0, x1, y1, text.
pub fn add_lines(l: &mut Layout, lines: &str) {
    let mut cleared = HashSet::new();
    for row in lines.lines() {
        let mut f = row.splitn(6, '\t');
        let page = f.next().and_then(|v| v.parse::<usize>().ok());
        let mut b = [0f32; 4];
        let ok = b.iter_mut().all(|v| f.next().and_then(|t| t.parse().ok()).filter(|n: &f32| n.is_finite()).map(|n| *v = n).is_some());
        let (Some(page), true, Some(text)) = (page, ok, f.next()) else { continue };
        let Some(p) = l.pages.get_mut(page) else { continue };
        if cleared.insert(page) {
            p.chars.clear();
        }
        let n = text.chars().count().max(1) as f32;
        let (step, height) = ((b[2] - b[0]) / n, b[3] - b[1]);
        let mut gap = Gap::Jump;
        for (k, ch) in text.chars().enumerate() {
            if ch.is_whitespace() {
                gap = if gap == Gap::Jump { Gap::Jump } else { Gap::Space };
                continue;
            }
            let x0 = b[0] + k as f32 * step;
            p.chars.push(Char {
                ch,
                code: 0,
                font: 0,
                x0,
                x1: x0 + step,
                y: b[1] + 0.78 * height,
                size: 0.8 * height,
                angle: 0,
                gap,
                drawn: gap == Gap::Space,
                fake_bold: false,
                hidden: false,
                color: 0,
                guessed: false,
                mcid: -1,
            });
            gap = Gap::None;
        }
    }
    if l.fonts.is_empty() {
        l.fonts.push(Default::default());
    }
}

/// `f(0..n)` on all cores, in order.
pub(crate) fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = if cfg!(target_family = "wasm") { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()) };
    let threads = cores.min(n.div_ceil(4));
    if threads <= 1 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|s| {
        let work: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if k >= n {
                            break out;
                        }
                        out.push((k, f(k)));
                    }
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    done.sort_by_key(|x| x.0);
    done.into_iter().map(|x| x.1).collect()
}

/// `each` for things that are used up.
fn each_owned<T: Send, U: Send>(all: Vec<T>, f: impl Fn(usize, T) -> U + Sync) -> Vec<U> {
    let all: Vec<std::sync::Mutex<Option<T>>> = all.into_iter().map(|x| std::sync::Mutex::new(Some(x))).collect();
    let take = |k: usize| all[k].lock().unwrap_or_else(|e| e.into_inner()).take();
    each(all.len(), |k| take(k).map(|x| f(k, x))).into_iter().flatten().collect()
}

/// What holds for the document as a whole.
struct Stats {
    /// The size of most of the text, and how far its lines are apart.
    body: f32,
    leading: f32,
    /// Do the tags of the file tell headings from the rest, credibly?
    tags: bool,
}

fn stats(sheets: &[Sheet]) -> Stats {
    let mut sizes: HashMap<u32, usize> = HashMap::new();
    let (mut lines, mut headed) = (0usize, 0usize);
    for l in sheets.iter().flat_map(|s| &s.lines).filter(|l| l.table == 0) {
        lines += 1;
        headed += (1..=page::TITLE).contains(&l.role) as usize;
        if l.style & MONO == 0 {
            // Underlines of forms and leader dots say nothing about the size.
            *sizes.entry((l.size * 4.0).round() as u32).or_default() += l.text.chars().filter(|c| c.is_alphanumeric()).count();
        }
    }
    let body = sizes.iter().max_by_key(|x| (*x.1, *x.0)).map_or(10.0, |x| *x.0 as f32 / 4.0).max(1.0);
    let mut gaps: HashMap<u32, usize> = HashMap::new();
    for s in sheets {
        for w in s.lines.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let d = b.y - a.y;
            if a.region == b.region && (a.size - body).abs() < 0.05 * body && (b.size - body).abs() < 0.05 * body && d > 0.8 * body && d < 3.0 * body {
                *gaps.entry((d * 4.0).round() as u32).or_default() += 1;
            }
        }
    }
    let leading = gaps.iter().max_by_key(|x| (*x.1, u32::MAX - *x.0)).map_or(1.2 * body, |x| *x.0 as f32 / 4.0);
    Stats { body, leading, tags: headed >= 2 && headed * 8 < lines }
}

/// What a line at the top or bottom of a page would be on every page.
fn pattern(t: &str) -> String {
    let mut o = String::new();
    let mut digits = false;
    for c in t.chars().take(120) {
        if c.is_ascii_digit() {
            if !digits {
                o.push('0');
            }
            digits = true;
        } else if !c.is_whitespace() {
            o.extend(c.to_lowercase());
            digits = false;
        }
    }
    // The same head with and without the page number set beside it.
    for end in ["page0of0", "page0", "|0"] {
        if o.len() > end.len() && o.ends_with(end) {
            o.truncate(o.len() - end.len());
        }
    }
    o
}

/// "7", "- 7 -", "Page 7 of 12", "vii".
fn page_number(t: &str) -> bool {
    let t = t.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '|' | '[' | ']' | '(' | ')' | '·' | '•'));
    let t = ["Page ", "page ", "PAGE ", "p. ", "P. "].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t);
    let number = |n: &str| !n.is_empty() && n.len() <= 5 && n.bytes().all(|c| c.is_ascii_digit());
    let roman = |n: &str| !n.is_empty() && n.len() <= 6 && n.bytes().all(|c| b"ivxl".contains(&c));
    match t.split_once(" of ").or_else(|| t.split_once('/')) {
        Some((a, b)) => number(a.trim()) && number(b.trim()),
        None => number(t) || roman(t),
    }
}

/// For each line of each page: is it a running header (1) or footer (2)?
fn margins(sheets: &[Sheet], stats: &Stats) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = sheets.iter().map(|s| vec![0; s.lines.len()]).collect();
    // (page, line, top or bottom, key)
    let mut found: Vec<(usize, usize, u8, String, i32)> = Vec::new();
    for (p, s) in sheets.iter().enumerate() {
        if s.lines.is_empty() {
            continue;
        }
        let mut by_y: Vec<usize> = (0..s.lines.len()).filter(|&k| s.lines[k].table == 0).collect();
        by_y.sort_by(|&a, &b| s.lines[a].y.total_cmp(&s.lines[b].y));
        // The outermost rows: the few lines at each end.
        for (side, list) in [(1u8, by_y.iter().copied().take(4).collect::<Vec<_>>()), (2, by_y.iter().rev().copied().take(4).collect())] {
            for k in list {
                let l = &s.lines[k];
                let zone = if side == 1 { l.y < 0.16 * s.height && l.size < 1.3 * stats.body } else { l.y > 0.87 * s.height };
                if zone {
                    found.push((p, k, side, pattern(&l.text), (l.y / 8.0).round() as i32));
                }
            }
        }
    }
    let mut same: HashMap<(u8, &str), Vec<(usize, i32)>> = HashMap::new();
    let mut places: HashMap<(u8, i32), usize> = HashMap::new();
    for (p, _, side, key, y) in &found {
        same.entry((*side, key)).or_default().push((*p, *y));
        *places.entry((*side, *y)).or_default() += 1;
    }
    let need = if sheets.len() <= 4 { 2 } else { 3 };
    let mut verdict = Vec::new();
    for (p, k, side, key, y) in &found {
        let l = &sheets[*p].lines[*k];
        let list = &same[&(*side, key.as_str())];
        // At the same height on other pages.
        let pages: HashSet<usize> = list.iter().take(200).filter(|x| x.1.abs_diff(*y) <= 1).map(|x| x.0).collect();
        let repeated = pages.len() >= need && !key.is_empty();
        let number = page_number(&l.text) && if *side == 1 { l.y < 0.1 * sheets[*p].height } else { l.y > 0.9 * sheets[*p].height };
        // A running title that changes: the page number beside it, at a height used all through.
        let running = sheets.len() > 4
            && places[&(*side, *y)] * 2 > sheets.len()
            && (l.text.split_whitespace().next().is_some_and(page_number) || l.text.split_whitespace().next_back().is_some_and(page_number))
            && l.text.len() < 120;
        if repeated || number || running {
            verdict.push((*p, *k, *side));
        }
    }
    for (p, k, side) in verdict {
        out[p][k] = side;
    }
    out
}

/// A block being put together.
struct Draft {
    b: Block,
    /// Start in `b.text`, box, page, style and link of each word.
    words: Vec<(usize, [f32; 4], usize, u8, String)>,
    size: f32,
    style: u8,
    /// Of the first and the last line.
    first_x0: f32,
    /// Where the words of a list item start, behind its marker.
    text_x0: f32,
    min_x0: f32,
    last: Line,
    last_page: usize,
    /// Is the last line as wide as its column?
    full: bool,
    /// The first line starts further in than its column.
    indented: bool,
    lines: usize,
    /// One of its lines is of a table of contents.
    led: bool,
    /// A heading only by its looks, which more of its kind would take back.
    weak: bool,
    outline: u8,
    code: Vec<(f32, f32, String)>,
}

fn word_box(w: &page::Word) -> [f32; 4] {
    [w.x0, w.y - 0.8 * w.size, w.x1, w.y + 0.22 * w.size]
}

fn join(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Words of the document, to tell whether a hyphen at a line end is a real one.
/// Only their hashes are kept: there are very many.
#[derive(Default)]
struct Vocabulary(HashSet<u64>, std::collections::hash_map::RandomState);

impl Vocabulary {
    /// A word as if it were written small, made of up to three pieces.
    fn hash(&self, pieces: &[&str]) -> u64 {
        use std::hash::{BuildHasher, Hasher};
        let mut h = self.1.build_hasher();
        let mut buffer = [0u8; 64];
        let mut n = 0;
        for c in pieces.iter().flat_map(|p| p.chars()).flat_map(char::to_lowercase) {
            if n + 4 > buffer.len() {
                h.write(&buffer[..n]);
                n = 0;
            }
            n += c.encode_utf8(&mut buffer[n..]).len();
        }
        h.write(&buffer[..n]);
        h.finish()
    }

    fn add(&mut self, w: &str) {
        let h = self.hash(&[w]);
        self.0.insert(h);
    }

    fn has(&self, pieces: &[&str]) -> bool {
        self.0.contains(&self.hash(pieces))
    }

    fn new(sheets: &[Sheet]) -> Vocabulary {
        let mut all = Vocabulary::default();
        for l in sheets.iter().flat_map(|s| &s.lines) {
            for w in l.text.split(|c: char| !(c.is_alphanumeric() || c == '-')) {
                if w.len() > 2 && w.len() < 40 && !w.ends_with('-') && !w.starts_with('-') && all.0.len() < 400_000 {
                    all.add(w);
                }
            }
        }
        all
    }

    /// Should the hyphen between `a` and `b` stay?
    fn keep(&self, a: &str, b: &str) -> bool {
        if self.has(&[a, b]) {
            return false;
        }
        if a.contains('-') || self.has(&[a, "-", b]) {
            return true;
        }
        // Two whole words that are never written as one.
        if a.len() >= 5 && b.len() >= 5 && self.has(&[a]) && self.has(&[b]) {
            return true;
        }
        matches!(a.to_lowercase().as_str(), "self" | "well" | "non" | "cross" | "half" | "quasi" | "high" | "low" | "long" | "short" | "so" | "e") && self.has(&[b])
    }
}

impl Draft {
    fn new(kind: Kind, page: usize, line: &Line, column: (f32, f32)) -> Draft {
        let mut d = Draft {
            b: Block::new(kind, page, [line.x0, line.y - 0.8 * line.size, line.x1, line.y + 0.22 * line.size]),
            words: Vec::new(),
            size: line.size,
            style: line.style,
            first_x0: line.x0,
            text_x0: f32::MAX,
            min_x0: line.x0,
            last: Line::default(),
            last_page: page,
            full: false,
            indented: line.x0 > column.0 + 0.8 * line.size,
            lines: 0,
            led: false,
            weak: false,
            outline: 0,
            code: Vec::new(),
        };
        d.full = line.x1 > column.1 - 1.5 * line.size;
        d
    }

    /// Adds a line; `skip` words at its start are not text (a list marker).
    fn add(&mut self, line: &Line, links: &[String], page: usize, column: (f32, f32), vocabulary: &Vocabulary, skip: usize) {
        self.b.bbox = if page == self.b.page { join(self.b.bbox, [line.x0, line.y - 0.8 * line.size, line.x1, line.y + 0.22 * line.size]) } else { self.b.bbox };
        self.min_x0 = self.min_x0.min(line.x0);
        self.full = line.x1 > column.1 - 1.5 * line.size;
        self.lines += 1;
        self.last = Line { words: Vec::new(), starts: Vec::new(), text: String::new(), ..*line };
        self.last_page = page;
        if self.b.kind == Kind::Code {
            self.code.push((line.x0, line.y, spaced(line)));
        }
        let cut = if skip == 0 { 0 } else { line.starts.get(skip).map_or(line.text.len(), |&s| s as usize) };
        let new = &line.text[cut..];
        if new.is_empty() {
            return;
        }
        let text = &mut self.b.text;
        if !text.is_empty() {
            let before = text.chars().rev().nth(1);
            let first = new.chars().next().unwrap_or(' ');
            if text.ends_with('\u{ad}') {
                text.pop();
            } else if (text.ends_with('-') || text.ends_with('\u{2010}')) && before.is_some_and(char::is_alphanumeric) {
                // The last word, or as much of an endless one as matters.
                let mut end = text.len() - if text.ends_with('-') { 1 } else { 3 };
                let from = text[..end].char_indices().rev().take(60).find(|x| !(x.1.is_alphabetic() || x.1 == '-')).map(|x| x.0 + x.1.len_utf8());
                let from = from.unwrap_or_else(|| text[..end].char_indices().rev().nth(59).map_or(0, |x| x.0));
                end = end.max(from);
                let a = &text[from..end];
                let b = new.split(|c: char| !c.is_alphabetic()).next().unwrap_or("");
                // "English-" "to-German"
                let compound = new[b.len()..].starts_with('-') && new[b.len() + 1..].starts_with(char::is_alphabetic);
                if first.is_lowercase() && before.is_some_and(char::is_alphabetic) && !b.is_empty() && !matches!(b, "and" | "or" | "und" | "oder") && !compound && !vocabulary.keep(a, b) {
                    text.pop();
                } else if matches!(b, "and" | "or" | "und" | "oder") {
                    text.push(' ');
                }
            } else if !text::unspaced(text, new) {
                text.push(' ');
            }
        }
        let base = text.len();
        text.push_str(new);
        self.led |= leaders(new);
        for (w, &s) in line.words.iter().zip(&line.starts).skip(skip) {
            let link = if w.link > 0 { links.get(w.link as usize - 1).cloned().unwrap_or_default() } else { String::new() };
            self.words.push((base + s as usize - cut, word_box(w), page, w.style, link));
        }
    }

    /// Joins the block that goes on with this one.
    fn extend(&mut self, mut other: Draft, vocabulary: &Vocabulary) {
        let line = Line { text: std::mem::take(&mut other.b.text), ..other.last.clone() };
        let mut all = Line { words: Vec::new(), starts: Vec::new(), ..line };
        all.x0 = self.last.x0;
        all.x1 = self.last.x1;
        let (words, full, last, page) = (std::mem::take(&mut other.words), other.full, other.last, other.last_page);
        let cut = self.b.text.len();
        let own = self.b.page;
        // The box stays on the page where it starts.
        self.add(&all, &[], usize::MAX, (0.0, 0.0), vocabulary, 0);
        self.b.page = own;
        let base = self.b.text.len() - all.text.len();
        debug_assert!(base <= cut + 2);
        self.words.extend(words.into_iter().map(|w| (w.0 + base, w.1, w.2, w.3, w.4)));
        (self.full, self.last, self.last_page) = (full, last, page);
    }

    fn finish(mut self) -> Block {
        if self.b.kind == Kind::Code && self.lines == 1 {
            // A lone address or name in typewriter type is no code.
            let t = self.b.text.trim();
            if !t.contains([';', '{', '}', '(', '=', '$', '<', '>', '\\', '|', '#']) && !t.starts_with(['-', '/']) && t.split_whitespace().count() < 8 && (t.contains('@') || t.contains("://") || t.contains("www.")) {
                self.b.kind = Kind::Paragraph;
            }
        }
        if self.b.kind == Kind::Code {
            self.b.text = code_text(&self.code, self.size);
            return self.b;
        }
        let b = &mut self.b;
        if matches!(b.kind, Kind::Paragraph | Kind::ListItem | Kind::Footnote | Kind::Caption) {
            let mut from = 0;
            for (a, z) in text::sentences(&b.text) {
                while from < self.words.len() && self.words.get(from + 1).is_some_and(|w| w.0 <= a) {
                    from += 1;
                }
                let mut bbox: Option<([f32; 4], usize)> = None;
                for w in self.words[from..].iter().take_while(|w| w.0 < z) {
                    bbox = Some(match bbox {
                        None => (w.1, w.2),
                        Some((b, p)) if p == w.2 => (join(b, w.1), p),
                        Some(x) => x,
                    });
                }
                b.sentences.push(Sentence { text: b.text[a..z].to_string(), bbox: bbox.map_or(b.bbox, |x| x.0) });
            }
            b.marks = marks(&b.text, &self.words);
        } else if matches!(b.kind, Kind::Title | Kind::Heading) {
            b.marks = marks(&b.text, &self.words).into_iter().filter(|m| !m.link.is_empty()).map(|m| Mark { bold: false, italic: false, ..m }).collect();
        }
        self.b
    }
}

/// Runs of words that are bold, italic or part of a link.
fn marks(text: &str, words: &[(usize, [f32; 4], usize, u8, String)]) -> Vec<Mark> {
    let mut out: Vec<Mark> = Vec::new();
    let mut now: Option<Mark> = None;
    for (k, w) in words.iter().enumerate() {
        let end = words.get(k + 1).map_or(text.len(), |n| n.0);
        let Some(word) = text.get(w.0..end) else { continue };
        let to = w.0 + word.trim_end().len();
        let (bold, italic) = (w.3 & BOLD != 0, w.3 & ITALIC != 0);
        match &mut now {
            Some(m) if m.bold == bold && m.italic == italic && m.link == w.4 && text.get(m.to..w.0).is_some_and(|t| t.trim().is_empty()) => m.to = to,
            _ => {
                out.extend(now.take());
                now = (bold || italic || !w.4.is_empty()).then(|| Mark { from: w.0, to, bold, italic, link: w.4.clone() });
            }
        }
    }
    out.extend(now);
    out.retain_mut(|m| {
        let t = text.get(m.from..m.to).unwrap_or("");
        // Letters of formulas are set in italics, and lone signs in bold.
        let word = t.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 3);
        if !word || t.contains(['=', '∈', '≤', '≥', '∑', '∫']) {
            (m.bold, m.italic) = (false, false);
        } else if m.italic && t.contains(['(', '/', '+', '^']) && !t.contains(' ') {
            m.italic = false;
        }
        m.from < m.to && (m.bold || m.italic || !m.link.is_empty())
    });
    out
}

/// A line of code with the blanks its places ask for.
fn spaced(line: &Line) -> String {
    let (mut wide, mut n) = (0.0, 0);
    for w in &line.words {
        wide += w.x1 - w.x0;
        n += w.text.chars().count();
    }
    let step = if n > 0 && wide > 0.0 { wide / n as f32 } else { 0.6 * line.size };
    let mut o = String::new();
    let mut col = 0;
    for w in &line.words {
        // A word far out must not fill the memory with blanks.
        let want = ((w.x0 - line.x0) / step).round().clamp(0.0, 200.0) as usize;
        let pad = want.saturating_sub(col).max((col > 0 && w.spaced) as usize);
        o.extend(std::iter::repeat_n(' ', pad));
        o.push_str(&w.text);
        col += pad + w.text.chars().count();
    }
    o
}

fn code_text(lines: &[(f32, f32, String)], size: f32) -> String {
    let left = lines.iter().fold(f32::MAX, |m, l| m.min(l.0));
    let step = 0.6 * size.max(1.0);
    let mut o = String::new();
    let mut last = f32::NAN;
    for (x0, y, t) in lines {
        if !o.is_empty() {
            o.push('\n');
            if y - last > 1.9 * size {
                o.push('\n');
            }
        }
        o.extend(std::iter::repeat_n(' ', ((x0 - left) / step).round().clamp(0.0, 200.0) as usize));
        o.push_str(t);
        last = *y;
    }
    o
}

/// How a line looks as a heading: not at all, by its looks, or surely.
fn heading(l: &Line, column: (f32, f32), above: f32, next: Option<&Line>, stats: &Stats) -> u8 {
    let t = l.text.trim();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2 || t.len() > 220 || t.ends_with([',', ';']) && l.style & BOLD == 0 || l.style & MONO != 0 || leaders(t) || l.words.len() > 30 {
        return 0;
    }
    // Letters set apart one by one are a drawing, not words.
    if l.words.len() > 3 && l.words.iter().filter(|w| w.text.chars().count() < 2).count() * 2 > l.words.len() {
        return 0;
    }
    if stats.tags && (1..=page::TITLE).contains(&l.role) {
        return 2;
    }
    let ratio = l.size / stats.body;
    if ratio >= 1.17 && !(t.ends_with('.') && l.words.len() > 9) {
        return 2;
    }
    let width = (column.1 - column.0).max(1.0);
    let short = l.x1 - l.x0 < 0.8 * width;
    let apart = above > 1.3 * stats.leading;
    let bold = l.style & BOLD != 0;
    let upper = letters >= 4 && !t.chars().any(char::is_lowercase) && t.chars().any(char::is_uppercase);
    let centered = l.x0 > column.0 + 2.0 * l.size && ((l.x0 + l.x1) - (column.0 + column.1)).abs() < 0.08 * width;
    let mut words = t.split_whitespace();
    let first = words.next().unwrap_or("");
    let numbered = text::numbering(first).is_some() && words.next().is_some_and(|w| w.starts_with(|c: char| c.is_alphabetic() && !c.is_lowercase()));
    let sentence = t.ends_with(['.', ':']) && !numbered;
    let cjk = t.starts_with(['第', '（']) || t.chars().nth(1) == Some('、') || t.chars().nth(2) == Some('、');
    if text::named_heading(t).is_some() && short && (bold || upper || centered || apart || cjk) {
        return 2;
    }
    // Notes and annexes have headings smaller than the text of the document.
    let under = next.map_or(stats.body, |n| n.size.min(stats.body));
    let small = l.size < 0.93 * stats.body;
    // Some journals set them small, in bold capitals.
    let capitals = bold && upper && centered && ratio >= 0.88;
    // A heading in bold over two or three lines.
    let long = bold && apart && !sentence && ratio >= 0.85 && l.words.len() > 3 && next.is_some_and(|n| n.style & BOLD != 0 && n.y > l.y && n.y - l.y < 1.6 * l.size && (n.size - l.size).abs() < 0.3);
    if long && !text::caption(t) {
        return 1;
    }
    // In the same size, but another face, with room above: "Statistical analysis".
    let faced = apart && !sentence && ratio >= 0.93 && l.words.len() <= 9 && l.x1 - l.x0 < 0.7 * width && t.starts_with(char::is_uppercase) && !t.ends_with([',', '?', '!'])
        && l.x0 < column.0 + 1.5 * l.size && next.is_some_and(|n| n.face != l.face && n.y > l.y && n.y - l.y < 2.0 * stats.leading && n.x1 - n.x0 > 0.85 * width && n.text.starts_with(|c: char| !c.is_lowercase()));
    // Or in bold, small but with room above and plain text below.
    let labelled = bold && ratio >= 0.78 && !sentence && next.is_some_and(|n| n.style & BOLD == 0) || bold && upper && ratio >= 0.78;
    let fits = short || labelled && l.x1 - l.x0 < 0.97 * width;
    if text::caption(t) || small && !(apart && fits && (capitals || labelled || l.size >= 0.95 * under && (centered && (upper || bold) || bold && t.starts_with('§')))) {
        return 0;
    }
    let italic = l.style & ITALIC != 0;
    // A few words in italics on their own, with upright text below.
    let subhead = italic && apart && l.words.len() <= 14 && l.x1 - l.x0 < 0.95 * width && t.starts_with(char::is_uppercase) && !t.ends_with(['.', ':', ',', ';', '?']) && next.is_some_and(|n| n.style & ITALIC == 0 && n.y - l.y < 3.0 * stats.leading && (n.x1 - n.x0 > 0.8 * width || l.x1 - l.x0 < 0.6 * width));
    // A section number with a heading in italics, small letters and all.
    let first_part = text::numbering(first).is_some_and(|n| n >= 2);
    let looks = first_part && italic && apart && !sentence && l.words.len() <= 14
        || small && labelled && fits && apart
        || faced
        || bold && (short || (numbered || ratio > 1.08 || t.starts_with('§')) && apart && l.x1 - l.x0 < 0.97 * width) && (apart || numbered || upper || ratio > 1.05) && !sentence
        || upper && short && apart && (centered || numbered) && !sentence
        || numbered && apart && short && !sentence && (ratio > 1.05 || italic)
        || subhead;
    looks as u8
}

/// Which lines are of a long run of one kind of type: text, whatever its size.
/// A heading takes three or four lines at most.
fn running(s: &Sheet) -> Vec<bool> {
    let mut out = vec![false; s.lines.len()];
    let mut from = 0;
    for k in 1..=s.lines.len() {
        let goes_on = s.lines.get(k).is_some_and(|b| {
            let a = &s.lines[k - 1];
            let caps = |l: &Line| !l.text.chars().any(char::is_lowercase) && l.text.chars().any(char::is_uppercase);
            a.table == 0 && b.table == 0 && a.region == b.region && (a.size - b.size).abs() < 0.04 * a.size + 0.3 && a.style & (BOLD | ITALIC) == b.style & (BOLD | ITALIC) && caps(a) == caps(b) && b.y - a.y < 1.7 * a.size && b.y > a.y
        });
        if !goes_on {
            let mut run = &s.lines[from..k];
            // The first of them may be a heading in another face.
            if run.len() > 1 && run[0].face != run[1].face && run[0].x1 - run[0].x0 < 0.7 * (run[1].x1 - run[1].x0) {
                run = &run[1..];
                from += 1;
            }
            let wide = run.iter().fold(0f32, |m, l| m.max(l.x1 - l.x0));
            if run.len() >= 4 && run.iter().filter(|l| l.x1 - l.x0 > 0.8 * wide).count() >= 3 {
                out[from..k].fill(true);
            }
            from = k;
        }
    }
    out
}

/// The dots of a table of contents.
fn leaders(t: &str) -> bool {
    t.contains("....") || t.contains(". . . .") || t.contains("····") || t.contains("……") || t.contains("___")
}

/// A line as bookmarks name it: letters and figures only.
fn plain(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).take(120).flat_map(char::to_lowercase).collect()
}

/// Bookmarked headings by page.
fn outline(l: &Layout) -> HashMap<usize, Vec<(String, u8)>> {
    let mut out: HashMap<usize, Vec<(String, u8)>> = HashMap::new();
    for h in l.outline.iter().take(20_000) {
        let Some((page, _)) = h.target else { continue };
        let t = plain(&h.title);
        let list = out.entry(page).or_default();
        if t.len() >= 3 && list.len() < 100 {
            list.push((t, h.level.min(5) as u8 + 1));
        }
    }
    out
}

/// The level of the bookmark that names this line, or 0.
fn bookmarked(marks: Option<&Vec<(String, u8)>>, text: &str) -> u8 {
    let Some(marks) = marks else { return 0 };
    let t = plain(text);
    if t.len() < 3 {
        return 0;
    }
    marks
        .iter()
        .find(|(m, _)| *m == t || t.len() >= 8 && m.starts_with(&t) || m.len() >= 4 && t.ends_with(m.as_str()) && t.len() - m.len() <= 4 || m.len() >= 8 && t.starts_with(m.as_str()) && t.len() - m.len() <= 2)
        .map_or(0, |m| m.1)
}

fn assemble(l: &Layout, sheets: Vec<Sheet>, stats: &Stats) -> Vec<Draft> {
    let margin = margins(&sheets, stats);
    let vocabulary = Vocabulary::new(&sheets);
    let bookmarks = outline(l);
    let slides = sheets.len() > 2 && sheets.iter().filter(|s| s.width > 1.2 * s.height).count() * 10 > sheets.len() * 8 && sheets.iter().map(|s| s.lines.len()).sum::<usize>() < 25 * sheets.len();
    // Each page on its own: what goes on over pages is joined afterwards.
    let pages: Vec<Vec<Draft>> = each_owned(sheets.into_iter().zip(margin).collect(), |number, (s, margin): (Sheet, Vec<u8>)| {
        let mut out: Vec<Draft> = Vec::new();
        let marks = bookmarks.get(&number);
        let running = running(&s);
        // The title of a slide: the largest line in its upper part.
        let top = if slides {
            (0..s.lines.len())
                .filter(|&k| s.lines[k].y < 0.4 * s.height && s.lines[k].table == 0 && margin[k] == 0 && s.lines[k].text.chars().any(char::is_alphabetic))
                .max_by(|&a, &b| s.lines[a].size.total_cmp(&s.lines[b].size).then(s.lines[b].y.total_cmp(&s.lines[a].y)))
        } else {
            None
        };
        // Is the draft at the end of `out` one that a line of this page may join?
        let mut open = false;
        let mut footnotes: Option<u32> = None;
        let mut items: Vec<f32> = Vec::new();
        for (k, line) in s.lines.iter().enumerate() {
            let region = s.regions.get(line.region as usize).map_or((line.x0, line.x1), |r| (r.x0, r.x1));
            if line.table > 0 {
                let t = &s.tables[line.table as usize - 1];
                let mut d = Draft::new(Kind::Table, number, line, region);
                d.b.bbox = t.bbox;
                d.b.rows = t.grid().iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect();
                d.b.header = t.header;
                d.b.caption = t.caption.clone();
                out.push(d);
                open = false;
                continue;
            }
            // A rule drawn with dots or dashes says nothing.
            if line.text.len() >= 4 && line.text.chars().all(|c| matches!(c, '.' | '·' | '…' | '_' | '-' | '—' | '–' | '=' | '*' | ' ')) {
                continue;
            }
            if margin[k] > 0 {
                let kind = if margin[k] == 1 { Kind::Header } else { Kind::Footer };
                let mut d = Draft::new(kind, number, line, region);
                d.add(line, &s.links, number, region, &vocabulary, 0);
                out.push(d);
                open = false;
                continue;
            }
            let before = k.checked_sub(1).map(|j| &s.lines[j]).filter(|p| p.region == line.region && p.table == 0);
            let mut above = before.map_or(10.0 * line.size, |p| line.y - p.y);
            if before.is_some_and(|p| p.size > 1.04 * line.size && p.style & BOLD != 0) && out.last().is_some_and(|d| d.b.kind == Kind::Heading) {
                above = above.max(2.0 * stats.leading);
            }
            // Small print under a rule, or after a gap with a number, at the foot.
            if footnotes != Some(line.region) && line.y > 0.6 * s.height && line.size < 0.93 * stats.body {
                let ruled = s.feet.iter().any(|f| line.x0 >= f[0] - 30.0 && line.x0 <= f[1] && line.y > f[2] && line.y - f[2] < 2.5 * line.size);
                // Nothing but small print follows notes.
                let last = || s.lines[k..].iter().take(60).filter(|o| o.region == line.region && o.table == 0).all(|o| o.size < 0.97 * stats.body);
                let noted = line.role == page::NOTE
                    || above > 1.4 * stats.leading && line.words.first().is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '∗' | '¹' | '²' | '³')) && w.text.len() <= 3) && last();
                if ruled || noted {
                    footnotes = Some(line.region);
                }
            }
            if footnotes == Some(line.region) && line.size < 0.97 * stats.body {
                let starts = line.words.first().is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '∗' | '¹' | '²' | '³' | '§')));
                match out.last_mut() {
                    Some(d) if open && d.b.kind == Kind::Footnote && !starts => d.add(line, &s.links, number, region, &vocabulary, 0),
                    _ => {
                        let mut d = Draft::new(Kind::Footnote, number, line, region);
                        d.add(line, &s.links, number, region, &vocabulary, 0);
                        out.push(d);
                        open = true;
                    }
                }
                continue;
            }
            let outlined = bookmarked(marks, &line.text);
            let next = s.lines[k + 1..].iter().take(4).find(|n| n.size > 0.8 * line.size || n.text.len() > 12).filter(|n| n.region == line.region && n.table == 0);
            let mut level = heading(line, region, above, next, stats);
            if running[k] && !(stats.tags && (1..=page::TITLE).contains(&line.role)) {
                level = 0;
            }
            if outlined > 0 && line.size > 0.93 * stats.body && !leaders(&line.text) {
                level = 2;
            }
            if top == Some(k) {
                level = 2;
            } else if slides && outlined == 0 {
                // What else is large on a slide belongs to its drawing.
                level = 0;
            }
            // Untagged as a heading in a file whose tags know headings.
            if level == 1 && stats.tags && line.role == 0 && line.size < 1.05 * stats.body && line.style & BOLD == 0 {
                level = 0;
            }
            let marker = line.words.first().filter(|_| line.words.len() > 1 && !line.rtl).and_then(|w| text::marker(&w.text));
            let glued = marker.is_none() && line.text.starts_with(['•', '▪', '‣', '◦']) && line.text.chars().nth(1).is_some();
            let same_row = before.is_some_and(|p| (line.y - p.y).abs() < 0.3 * line.size);
            let draft = out.last_mut().filter(|_| open);
            // A line of a heading goes on.
            if let Some(d) = draft {
                if d.b.kind == Kind::Heading {
                    let like = (line.size - d.size).abs() < 0.04 * d.size + 0.3 && line.style & BOLD == d.style & BOLD && line.region == d.last.region;
                    let near = line.y - d.last.y < 1.55 * d.size.max(stats.body);
                    let fresh = line.words.first().is_some_and(|w| text::numbering(&w.text).is_some()) || text::named_heading(&line.text).is_some() || marker.is_some();
                    // "ARTICLE II" and its name on the next line belong together.
                    let naming = d.lines == 1 && text::named_heading(&d.b.text).is_some() && d.b.text.split_whitespace().count() <= 3 && level > 0;
                    if (like && near && !fresh && d.lines < 4 && (level > 0 || !d.weak) && (level > 0 || line.x1 - line.x0 < 0.9 * (region.1 - region.0))) || naming && near {
                        d.add(line, &s.links, number, region, &vocabulary, 0);
                        continue;
                    }
                }
            }
            if level > 0 && !(marker.as_ref().is_some_and(|m| m.1) && level < 2) && !(marker.is_some() && level == 0) {
                let mut d = Draft::new(Kind::Heading, number, line, region);
                d.weak = level == 1 && outlined == 0;
                d.outline = outlined;
                d.add(line, &s.links, number, region, &vocabulary, 0);
                out.push(d);
                open = true;
                items.clear();
                continue;
            }
            if line.style & MONO != 0 {
                match out.last_mut() {
                    Some(d) if open && d.b.kind == Kind::Code && d.last.region == line.region && line.y - d.last.y < 3.2 * line.size => d.add(line, &s.links, number, region, &vocabulary, 0),
                    _ => {
                        let mut d = Draft::new(Kind::Code, number, line, region);
                        d.add(line, &s.links, number, region, &vocabulary, 0);
                        out.push(d);
                        open = true;
                    }
                }
                continue;
            }
            // Right-to-left text is put in order letter by letter: its bullet
            // is at one end of it.
            let turned = line.rtl && (line.text.starts_with("• ") || line.text.ends_with(" •"));
            // "(a) and\n(b) in 7.53": a full line of running text goes on, whatever
            // the next one starts with.
            let wrapped = marker.as_ref().is_some_and(|m| !m.1)
                && out.last().is_some_and(|d| {
                    open && d.b.kind == Kind::Paragraph && d.full && d.last.region == line.region && (d.last.x0 - line.x0).abs() < 0.5 * line.size && line.y - d.last.y < 1.3 * stats.leading && !d.b.text.ends_with(['.', ':', ';', '!', '?'])
                });
            if !wrapped && (marker.is_some() || glued || turned) {
                let mut d = Draft::new(Kind::ListItem, number, line, region);
                match marker {
                    Some((m, bullet)) => {
                        d.b.marker = if bullet { "•".into() } else { m };
                        d.add(line, &s.links, number, region, &vocabulary, 1);
                        d.text_x0 = line.words.get(1).map_or(f32::MAX, |w| w.x0);
                    }
                    None if turned => {
                        d.b.marker = "•".into();
                        d.add(line, &s.links, number, region, &vocabulary, 0);
                        d.b.text = d.b.text.trim_matches([' ', '•']).to_string();
                        d.words.iter_mut().for_each(|w| w.0 = 0);
                    }
                    None => {
                        d.b.marker = "•".into();
                        d.add(line, &s.links, number, region, &vocabulary, 0);
                        let cut = d.b.text.chars().next().map_or(0, char::len_utf8);
                        d.b.text.drain(..cut);
                        d.words.iter_mut().for_each(|w| w.0 = w.0.saturating_sub(cut));
                    }
                }
                // Items that start further in are of the list inside.
                while items.last().is_some_and(|&x| line.x0 < x - 0.6 * line.size) {
                    items.pop();
                }
                if items.last().is_none_or(|&x| line.x0 > x + 0.6 * line.size) && items.len() < 6 {
                    items.push(line.x0);
                }
                d.b.level = items.len() as u8;
                out.push(d);
                open = true;
                continue;
            }
            let caption = text::caption(&line.text);
            let more = out.last_mut().filter(|d| {
                open && !caption && matches!(d.b.kind, Kind::Paragraph | Kind::ListItem | Kind::Caption) && d.last.region == line.region && goes_on(d, line, region, stats, same_row)
            });
            match more {
                Some(d) => d.add(line, &s.links, number, region, &vocabulary, 0),
                None => {
                    let kind = if caption || line.role == page::CAPTION && stats.tags { Kind::Caption } else { Kind::Paragraph };
                    let mut d = Draft::new(kind, number, line, region);
                    d.add(line, &s.links, number, region, &vocabulary, 0);
                    out.push(d);
                    open = true;
                    items.clear();
                }
            }
        }
        out
    });
    let mut out: Vec<Draft> = pages.into_iter().flatten().collect();
    drop_caps(&mut out, stats);
    forms(&mut out);
    stitch(out, stats, &vocabulary)
}

/// Does this line belong to the paragraph above it?
fn goes_on(d: &Draft, line: &Line, column: (f32, f32), stats: &Stats, same_row: bool) -> bool {
    if same_row {
        return true;
    }
    let p = &d.last;
    let dy = line.y - p.y;
    let size = line.size.max(1.0);
    let leading = stats.leading * (d.size / stats.body).clamp(0.7, 2.0);
    if dy < -0.5 * size || dy > 1.3 * leading + 0.15 * size || (line.size - d.size).abs() > 0.09 * d.size + 0.2 {
        return false;
    }
    if d.led || leaders(&line.text) || line.style & BOLD != d.style & BOLD && d.lines == 1 && !d.full {
        return false;
    }
    let first = line.text.chars().next().unwrap_or(' ');
    let lower = first.is_lowercase();
    let width = line.words.first().map_or(0.0, |w| w.x1 - w.x0);
    let room = if p.rtl { p.x0 - column.0 } else { column.1 - p.x1 };
    if d.b.kind == Kind::ListItem {
        // Set under the words of the item, it belongs to it.
        if (line.x0 - d.text_x0).abs() < 0.3 * size && d.text_x0 > d.first_x0 + 0.8 * size && !line.words.first().is_some_and(|w| line.words.len() > 1 && text::marker(&w.text).is_some()) {
            return true;
        }
        // Lines of an item stand further in than its marker, or go on where
        // the one above had no room left.
        if line.x0 < d.first_x0 + 0.5 * size && !lower && room > width + 0.6 * size {
            return false;
        }
    } else {
        // A first line stands further in, or further out than the rest.
        if line.x0 > p.x0 + 0.9 * size && (d.lines > 1 || d.b.text.ends_with(['.', '!', '?', ':'])) && !lower {
            return false;
        }
        // Back from beside a drop cap to where the first line started.
        let back = lower && p.x0 > d.first_x0 + 0.9 * size && (line.x0 - d.first_x0).abs() < 0.5 * size;
        if d.lines > 1 && line.x0 < p.x0 - 0.9 * size && !(d.lines == 2 && d.indented) && !back {
            return false;
        }
    }
    let ended = d.b.text.ends_with(['.', '!', '?', ':', '。', '！', '？', '؟', '”', '"']);
    // The next word would have fitted on the line above: it was ended on purpose.
    if !lower && room > width + 0.6 * size && (ended || room > width + 0.25 * (column.1 - column.0)) {
        return false;
    }
    true
}

/// A large first letter stands beside the lines it begins.
fn drop_caps(out: &mut Vec<Draft>, stats: &Stats) {
    for k in 0..out.len() {
        let d = &out[k];
        let mut c = d.b.text.chars();
        let (Some(cap), None) = (c.next(), c.next()) else { continue };
        if !cap.is_uppercase() || d.size < 1.7 * stats.body {
            continue;
        }
        let (bbox, page) = (d.b.bbox, d.b.page);
        let beside = (k.saturating_sub(3)..(k + 4).min(out.len())).find(|&j| {
            let o = &out[j];
            j != k && o.b.page == page && o.b.kind == Kind::Paragraph && o.b.bbox[0] >= bbox[2] - 2.0 && o.b.bbox[0] < bbox[2] + 2.0 * stats.body && o.b.bbox[1] < bbox[3] && o.b.bbox[1] > bbox[1] - stats.body
        });
        if let Some(j) = beside {
            let n = cap.len_utf8();
            out[j].b.text.insert(0, cap);
            out[j].words.iter_mut().for_each(|w| w.0 += n);
            if let Some(w) = out[j].words.first_mut() {
                w.0 = 0;
            }
            out[j].b.bbox = join(out[j].b.bbox, bbox);
            out[k].b.text.clear();
        }
    }
    out.retain(|d| !d.b.text.is_empty() || d.b.kind == Kind::Table);
}

/// A page with a great many headings that only look like ones is a form or a
/// table of labels: they are text.
fn forms(all: &mut [Draft]) {
    let mut at = 0;
    while at < all.len() {
        let page = all[at].b.page;
        let n = all[at..].iter().take_while(|d| d.b.page == page).count().max(1);
        let on = &mut all[at..at + n];
        at += n;
        let weak = on.iter().filter(|d| d.weak && d.b.kind == Kind::Heading).count();
        if weak >= 8 && weak * 10 > on.len() * 3 {
            on.iter_mut().filter(|d| d.weak && d.b.kind == Kind::Heading && text::numbering(d.b.text.split_whitespace().next().unwrap_or("")).is_none()).for_each(|d| d.b.kind = Kind::Paragraph);
        }
    }
}

/// Joins paragraphs that a column or page break, a figure or a table cut.
fn stitch(all: Vec<Draft>, stats: &Stats, vocabulary: &Vocabulary) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::with_capacity(all.len());
    // The paragraph that may go on.
    let mut open: Option<usize> = None;
    // The last table with nothing but margins after it.
    let mut table: Option<usize> = None;
    for mut d in all {
        if d.b.kind == Kind::Table {
            if let Some(k) = table.filter(|&k| out[k].last_page + 1 == d.b.page && d.b.caption.is_empty() && out[k].b.rows.first().map(Vec::len) == d.b.rows.first().map(Vec::len)) {
                // It goes on from the page before; headings may stand there again.
                let repeated = d.b.rows.iter().zip(&out[k].b.rows).take(out[k].b.header).take_while(|(a, b)| a == b).count();
                let rows = d.b.rows.split_off(repeated);
                if out[k].b.rows.len() + rows.len() < 100_000 {
                    out[k].b.rows.extend(rows);
                    out[k].last_page = d.b.page;
                    continue;
                }
            }
            table = Some(out.len());
        } else if !matches!(d.b.kind, Kind::Header | Kind::Footer | Kind::Footnote) {
            table = None;
        }
        match d.b.kind {
            Kind::Header | Kind::Footer | Kind::Footnote | Kind::Caption | Kind::Table => out.push(d),
            Kind::Paragraph | Kind::ListItem => {
                if let Some(k) = open.filter(|_| d.b.kind == Kind::Paragraph) {
                    let a = &out[k];
                    let first = d.b.text.chars().next().unwrap_or(' ');
                    let hyphen = a.b.text.ends_with(['-', '\u{2010}', '\u{ad}']);
                    let ended = a.b.text.ends_with(['.', '!', '?', ':', '。', '！', '？', '؟']) || a.b.text.ends_with(".\u{201d}") || a.b.text.ends_with(".\"");
                    let elsewhere = d.b.page != a.last_page || d.last.region != a.last.region || d.b.bbox[1] > a.last.y + 2.5 * a.size;
                    let fits = (d.size - a.size).abs() < 0.08 * a.size && d.b.page <= a.last_page + 1;
                    let goes = first.is_lowercase() || hyphen || a.b.text.ends_with(',') || a.full && !d.indented && (first.is_alphanumeric() || first == '(') && !d.led && d.size >= 0.95 * stats.body;
                    if elsewhere && fits && !ended && goes {
                        out[k].extend(d, vocabulary);
                        continue;
                    }
                }
                open = Some(out.len());
                out.push(d);
            }
            _ => {
                open = None;
                out.push(d);
            }
        }
    }
    out
}

/// What stands between the title and the abstract or the first section, on the
/// same page: authors and where they work, however they are set.
fn bylines(all: &mut [Draft], title: usize) {
    let page = all[title].b.page;
    let end = all[title + 1..].iter().take(60).position(|d| {
        let t = d.b.text.trim();
        let first = t.split_whitespace().next().unwrap_or("");
        let low = plain(first);
        let opens = matches!(low.as_str(), "abstract" | "summary" | "introduction" | "keywords" | "contents" | "background") || low.starts_with("abstract");
        d.b.page != page || opens || text::numbering(first).is_some() || d.b.kind == Kind::Paragraph && t.len() > 250
    });
    // Only if it is found: else this is not the head of an article.
    let Some(end) = end else { return };
    if all[title + 1 + end].b.page != page {
        return;
    }
    all[title + 1..title + 1 + end].iter_mut().filter(|d| d.b.kind == Kind::Heading && d.outline == 0).for_each(|d| d.b.kind = Kind::Paragraph);
}

/// Which heading is the title, and how deep the others are.
fn levels(all: &mut [Draft], stats: &Stats, heights: &[f32]) {
    // The title: the largest text in the upper part of the first page.
    let first = all.iter().find(|d| matches!(d.b.kind, Kind::Paragraph | Kind::Heading)).map_or(0, |d| d.b.page);
    let title = all
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.b.page == first && first < 3 && matches!(d.b.kind, Kind::Heading | Kind::Paragraph) && d.lines <= 5 && d.size >= if d.style & BOLD != 0 { 1.15 } else { 1.2 } * stats.body && d.b.bbox[1] < 0.6 * heights.get(first).copied().unwrap_or(800.0) && d.b.text.chars().filter(|c| c.is_alphabetic()).count() >= 4
        })
        .max_by(|a, b| a.1.size.total_cmp(&b.1.size).then(b.0.cmp(&a.0)))
        .map(|x| x.0);
    if let Some(k) = title {
        let size = all[k].size;
        // Nothing else on the pages may be larger by much: else it is a heading like others.
        all[k].b.kind = Kind::Title;
        for d in all.iter_mut().filter(|d| d.b.kind == Kind::Heading && d.b.page == first && d.size > size) {
            d.weak = false;
        }
        bylines(all, k);
    }
    // Style of a heading: size in half points, bold, capitals.
    let style = |d: &Draft| ((d.size * 2.0).round() as i32, d.style & BOLD, !d.b.text.chars().any(char::is_lowercase));
    let mut marked = all.iter().filter(|d| d.b.kind == Kind::Heading && d.outline > 0).map(|d| d.outline);
    let nested = marked.next().is_some_and(|a| marked.any(|b| a != b));
    let depth = |d: &Draft| {
        let first = d.b.text.split_whitespace().next().unwrap_or("");
        if d.outline > 0 && nested {
            Some(d.outline)
        } else {
            text::named_heading(&d.b.text).or_else(|| text::numbering(first))
        }
    };
    let mut styles: HashMap<(i32, u8, bool), Vec<u8>> = HashMap::new();
    for d in all.iter().filter(|d| d.b.kind == Kind::Heading) {
        let s = styles.entry(style(d)).or_default();
        s.extend(depth(d));
    }
    let mut keys: Vec<(i32, u8, bool)> = styles.keys().copied().collect();
    keys.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
    let mut count: HashMap<(i32, u8, bool), usize> = HashMap::new();
    all.iter().filter(|d| d.b.kind == Kind::Heading).for_each(|d| *count.entry(style(d)).or_default() += 1);
    // Sizes of a cover or a chart are met once or twice: they take the level
    // where they stand and leave the ones below as they are.
    let often = (count.values().sum::<usize>() / 40).clamp(1, 3);
    let mut level_of: HashMap<(i32, u8, bool), u8> = HashMap::new();
    let (mut level, mut size) = (0u8, i32::MAX);
    for k in keys {
        let known = &mut styles.get_mut(&k).map(std::mem::take).unwrap_or_default();
        if known.is_empty() && count.get(&k).is_some_and(|&n| n < often) {
            level_of.insert(k, level.max(1).min(6));
            continue;
        }
        known.sort_unstable();
        level = match known.get(known.len() / 2) {
            Some(&l) => l.max(level),
            None if level == 0 => 1,
            None if size - k.0 >= 2 || size == k.0 => level + (size != k.0) as u8,
            None => level,
        };
        size = k.0;
        level_of.insert(k, level.clamp(1, 6));
    }
    let mut used = [false; 7];
    for d in all.iter_mut().filter(|d| d.b.kind == Kind::Heading) {
        d.b.level = depth(d).map_or_else(|| level_of.get(&style(d)).copied().unwrap_or(1), |l| l.clamp(1, 6));
        used[d.b.level as usize] = true;
    }
    // No level without the one above it.
    let mut map = [1u8; 7];
    let mut n = 0;
    for k in 1..7 {
        n += used[k] as u8;
        map[k] = n.max(1);
    }
    for d in all.iter_mut().filter(|d| d.b.kind == Kind::Heading) {
        d.b.level = map[d.b.level as usize];
    }
}

pub fn blocks(l: &Layout) -> Vec<Block> {
    let styles = page::styles(l);
    let under = crate::table::under(&l.pages);
    let sheets = each(l.pages.len(), |k| page::sheet(&l.pages[k], &styles, &l.roles, k, under));
    let heights: Vec<f32> = sheets.iter().map(|s| s.height).collect();
    let turns: Vec<Option<(i16, f32, f32)>> = sheets.iter().map(|s| s.turn).collect();
    let stats = stats(&sheets);
    let mut all = assemble(l, sheets, &stats);
    levels(&mut all, &stats, &heights);
    let mut all: Vec<Block> = each_owned(all, |_, d| d.finish());
    for b in &mut all {
        let Some((a, width, height)) = turns.get(b.page).copied().flatten() else { continue };
        turn_back(&mut b.bbox, a, width, height);
        b.sentences.iter_mut().for_each(|s| turn_back(&mut s.bbox, a, width, height));
    }
    all
}

fn quote(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 32 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
}

fn bbox(o: &mut String, b: &[f32; 4]) {
    let b = b.map(|v| if v.is_finite() { v } else { 0.0 });
    o.push_str(&format!("[{:.1},{:.1},{:.1},{:.1}]", b[0], b[1], b[2], b[3]));
}

pub fn json(l: &Layout, blocks: &[Block]) -> String {
    let mut o = String::from("{\"pages\":[");
    for (k, p) in l.pages.iter().enumerate() {
        let n = |v: f32| if v.is_finite() { v } else { 0.0 };
        o.push_str(&format!("{}{{\"width\":{:.1},\"height\":{:.1}}}", if k > 0 { "," } else { "" }, n(p.width), n(p.height)));
    }
    o.push_str("],\"blocks\":[");
    for (k, b) in blocks.iter().enumerate() {
        o.push_str(if k > 0 { ",{" } else { "{" });
        o.push_str(&format!("\"kind\":\"{}\",\"level\":{},\"page\":{},\"bbox\":", b.kind.name(), b.level, b.page));
        bbox(&mut o, &b.bbox);
        o.push_str(",\"text\":");
        quote(&mut o, &b.text);
        if !b.marker.is_empty() {
            o.push_str(",\"marker\":");
            quote(&mut o, &b.marker);
        }
        if b.kind == Kind::Table {
            o.push_str(",\"caption\":");
            quote(&mut o, &b.caption);
            o.push_str(&format!(",\"header\":{},\"rows\":[", b.header));
            for (i, row) in b.rows.iter().enumerate() {
                o.push_str(if i > 0 { ",[" } else { "[" });
                for (j, c) in row.iter().enumerate() {
                    if j > 0 {
                        o.push(',');
                    }
                    quote(&mut o, c);
                }
                o.push(']');
            }
            o.push(']');
        }
        if !b.sentences.is_empty() {
            o.push_str(",\"sentences\":[");
            for (i, s) in b.sentences.iter().enumerate() {
                o.push_str(if i > 0 { ",{\"text\":" } else { "{\"text\":" });
                quote(&mut o, &s.text);
                o.push_str(",\"bbox\":");
                bbox(&mut o, &s.bbox);
                o.push('}');
            }
            o.push(']');
        }
        o.push('}');
    }
    o.push_str("]}");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page file with this content, without an index: `Doc` finds the objects.
    fn file(content: &str) -> Vec<u8> {
        format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>endobj\n\
             5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>endobj\n\
             4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\ntrailer<</Root 1 0 R>>\n",
            content.len()
        )
        .into_bytes()
    }

    /// Text at x and y from the top.
    fn text(x: f32, y: f32, t: &str) -> String {
        format!("BT /F 10 Tf {x} {} Td ({t}) Tj ET\n", 800.0 - y)
    }

    fn read(content: &str) -> Vec<Block> {
        blocks(&crate::layout::layout(&file(content), 1).ok().unwrap())
    }

    fn tables(rows: &[&[&str]], x: &[f32]) -> String {
        rows.iter().enumerate().flat_map(|(k, r)| r.iter().zip(x).map(move |(c, &x)| text(x, 200.0 + 16.0 * k as f32, c))).collect()
    }

    #[test]
    fn figures_without_lines_are_a_table() {
        let rows: &[&[&str]] = &[&["Item", "Qty", "Price"], &["Green apples", "3", "1.50"], &["Ripe pears", "12", "6.00"], &["Red plums", "7", "2.10"]];
        let b = read(&tables(rows, &[72.0, 250.0, 350.0]));
        assert_eq!(b.len(), 1, "{b:?}");
        assert_eq!(b[0].kind, Kind::Table);
        assert_eq!(b[0].header, 1);
        assert_eq!(b[0].rows[2], ["Ripe pears", "12", "6.00"]);
        assert_eq!(crate::table::all(&crate::layout::layout(&file(&tables(rows, &[72.0, 250.0, 350.0])), 1).ok().unwrap().pages)[0].len(), 1);
    }

    #[test]
    fn a_grid_of_words_is_a_table() {
        let rows: &[&[&str]] = &[&["Name", "Role"], &["Ada", "Engineer"], &["Grace", "Admiral"]];
        let mut c = tables(rows, &[75.0, 205.0]);
        for k in 0..4 {
            c += &format!("70 {} 260 0.5 re f\n", 800.0 - (188.0 + 16.0 * k as f32));
        }
        for x in [70, 200, 330] {
            c += &format!("{x} {} 0.5 48 re f\n", 800.0 - 236.0);
        }
        let b = read(&c);
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Table], "{b:?}");
        assert_eq!(b[0].rows, [["Name", "Role"], ["Ada", "Engineer"], ["Grace", "Admiral"]]);
    }

    #[test]
    fn a_sidebar_is_not_mixed_into_the_text_beside_it() {
        let side = ["Article history:", "Received: 11 Feb 2026", "Accepted: 29 Apr 2026", "Online: 30 April", "Keywords:", "Risk Analysis; Planning", "Capacity; Terrorism", "Effectiveness; Libya"];
        let mut c: String = side.iter().enumerate().map(|(k, t)| text(40.0, 103.0 + 10.0 * k as f32, t)).collect();
        c += &(text(40.0, 88.0, "Information") + &text(200.0, 88.0, "ABSTRACT"));
        c += &(0..9).map(|k| text(200.0, 100.0 + 10.0 * k as f32, "the abstract goes on in its own lines and nothing else stands in it")).collect::<String>();
        let b = read(&c);
        let all = b.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        let abstract_ = vec!["the abstract goes on in its own lines and nothing else stands in it"; 9].join(" ");
        assert!(all.contains(&abstract_), "{all}");
    }

    #[test]
    fn cells_set_in_the_middle_of_their_rows() {
        let mut c = String::new();
        let mut y = 200.0;
        c += &(text(72.0, y, "Relation") + &text(300.0, y, "Value") + &text(420.0, y, "Effect"));
        for (name, value) in [("Leadership", "0.118"), ("Agility", "0.176"), ("Engagement", "0.291")] {
            c += &text(72.0, y + 20.0, name);
            c += &(text(300.0, y + 27.0, value) + &text(420.0, y + 27.0, "Small"));
            c += &text(72.0, y + 34.0, "on Performance");
            y += 28.0;
        }
        for line in [188.0, 208.0, 300.0] {
            c += &format!("60 {} 420 0.5 re f\n", 800.0 - line);
        }
        let b = read(&("BT /F 10 Tf 72 630 Td (Table 1. Effect sizes) Tj ET\n".to_string() + &c));
        let t = b.iter().find(|b| b.kind == Kind::Table).unwrap_or_else(|| panic!("{b:?}"));
        assert_eq!(t.rows.len(), 4, "{:?}", t.rows);
        assert_eq!(t.rows[1], ["Leadership on Performance", "0.118", "Small"]);
    }

    #[test]
    fn a_framed_title_is_no_table() {
        let mut c = String::new();
        for (x, y, t) in [(100.0, 210.0, "THE EFFECT OF DIGITAL LEADERSHIP ON THE WORK OF PEOPLE IN OFFICES"), (150.0, 230.0, "AND ON WHAT THEY GET DONE IN A YEAR OF IT"), (170.0, 250.0, "Arien Anjar Suharso and Andi Nu Graha, Malang")] {
            c += &text(x, y, t);
        }
        c += &(text(90.0, 280.0, "Submitted:") + &text(250.0, 280.0, "Revised:") + &text(420.0, 280.0, "Accepted:"));
        c += &(text(90.0, 292.0, "12 August 2026") + &text(250.0, 292.0, "17 August 2026") + &text(420.0, 292.0, "27 August 2026"));
        for line in [190.0, 265.0, 300.0] {
            c += &format!("72 {} 460 0.5 re f\n", 800.0 - line);
        }
        let b = read(&c);
        assert!(b.iter().all(|b| b.kind != Kind::Table), "{b:?}");
    }

    #[test]
    fn contents_and_prose_are_no_tables() {
        let toc: &[&[&str]] = &[&["Introduction", "1"], &["The method", "4"], &["The results", "9"], &["Conclusions", "15"], &["References", "17"]];
        let b = read(&tables(toc, &[72.0, 450.0]));
        assert!(b.iter().all(|b| b.kind != Kind::Table), "{b:?}");
        let prose: String = (0..12)
            .flat_map(|k| [text(50.0, 100.0 + 12.0 * k as f32, "words of the left column go on and on"), text(320.0, 100.0 + 12.0 * k as f32, "words of the right column do the same")])
            .collect();
        let b = read(&prose);
        assert!(b.iter().all(|b| b.kind == Kind::Paragraph), "{b:?}");
        let all = b.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(all.find("left").unwrap() < all.find("right").unwrap() && all.rfind("left").unwrap() < all.find("right").unwrap(), "{all}");
    }

    #[test]
    fn hyphens() {
        let mut v = Vocabulary::default();
        for w in ["information", "Well", "known", "state-of-the-art"] {
            v.add(w);
        }
        assert!(!v.keep("infor", "mation"));
        assert!(v.keep("well", "known"));
        assert!(v.keep("state-of-the", "art"));
        assert!(!v.keep("para", "graph"));
    }

    #[test]
    fn ocr_lines_make_blocks() {
        let mut l = crate::layout::layout(&file(""), 1).ok().unwrap();
        add_lines(&mut l, "0\t72\t80\t300\t100\tANNUAL REPORT\n0\t72\t120\t500\t132\tThe company did well in the year under review and it\n0\t72\t133\t300\t145\texpects more. Sales rose.\nnot a line\n7\t0\t0\t1\t1\tno such page\n");
        let b = blocks(&l);
        assert_eq!(b.len(), 2, "{b:?}");
        assert_eq!(b[1].sentences.len(), 2);
        assert!(json(&l, &b).contains("\"kind\":\"title\""));
    }
}
