//! Tables: from characters and ruling lines to rows and cells.
//!
//! A table is looked for at its caption ("Table 3 ..."), which nearly all in
//! articles have. Elsewhere lines that cross, lines of one width, and words
//! standing under each other show one (`drawn`, `aligned`).
//! Lines of one width that follow it mark the table; without lines, the text
//! below it is taken as long as it stands in columns. Columns are the vertical
//! white strips that (nearly) no row crosses.

use crate::layout::{Char, Gap, Kind, Page, Shape};
use std::cell::Cell as Shared;

/// Steps left for one page. Captions are compared with lines and lines with
/// words, so a page that has a hundred thousand of each would never be done;
/// a real one uses less than a hundredth of this.
struct Fuel(Shared<usize>);

impl Fuel {
    fn new(p: &Page) -> Fuel {
        Fuel(Shared::new(20_000_000 + 100 * (p.chars.len() + p.shapes.len())))
    }
    /// False once all is used up.
    fn take(&self, n: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(n));
        self.0.get() > 0
    }
}
/// No table has more columns than this.
const COLS: usize = 1000;

#[derive(Clone, Debug)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub colspan: usize,
    pub text: String,
    pub bbox: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct Table {
    /// "Table 3".
    pub label: String,
    /// The first line of the caption, label included.
    pub caption: String,
    pub bbox: [f32; 4],
    pub rows: usize,
    pub cols: usize,
    /// How many rows at the top are headings.
    pub header: usize,
    pub cells: Vec<Cell>,
}

impl Table {
    /// Text by row and column; a wide cell stands in its first column.
    pub fn grid(&self) -> Vec<Vec<&str>> {
        let mut g = vec![vec![""; self.cols]; self.rows];
        for c in &self.cells {
            g[c.row][c.col] = &c.text;
        }
        g
    }
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    x0: f32,
    x1: f32,
    y: f32,
    size: f32,
    /// A blank was drawn in front of it.
    drawn: bool,
}

/// Words that belong together: closer than columns ever are.
#[derive(Clone, Debug)]
struct Part {
    text: String,
    x0: f32,
    x1: f32,
    words: Vec<Word>,
}

impl Part {
    fn of(words: Vec<Word>) -> Part {
        let mut text = String::new();
        let mut x1 = f32::MIN;
        for w in &words {
            if !text.is_empty() && w.x0 - x1 > 0.12 * w.size {
                text.push(' ');
            }
            text.push_str(&w.text);
            x1 = x1.max(w.x1);
        }
        Part { text, x0: words.first().map_or(0.0, |w| w.x0), x1, words }
    }
}

struct Row {
    y: f32,
    size: f32,
    parts: Vec<Part>,
}

/// A word of a line of print: text, from, to, baseline, size, blank before it.
pub(crate) type Placed<'a> = (&'a str, f32, f32, f32, f32, bool);

fn row_of(w: &[Placed]) -> Row {
    let size = w.iter().fold(0f32, |m, w| m.max(w.4));
    let y = w.iter().find(|w| w.4 == size).map_or(0.0, |w| w.3);
    let mut parts: Vec<Vec<Word>> = Vec::new();
    let mut end = f32::MIN;
    for &(text, x0, x1, y, size, drawn) in w {
        let word = Word { text: text.to_string(), x0, x1, y, size, drawn };
        if x0 - end < 0.62 * size && !parts.is_empty() {
            end = end.max(x1);
            parts.last_mut().unwrap().push(word);
        } else {
            end = x1;
            parts.push(vec![word]);
        }
    }
    Row { y, size, parts: parts.into_iter().map(Part::of).collect() }
}

fn words(chars: &[Char]) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut last_y = f32::NAN;
    for c in chars.iter().filter(|c| !c.hidden && c.angle.abs() <= 10) {
        match out.last_mut() {
            // Scripts belong to the word they are attached to.
            Some(w) if c.gap == Gap::None && c.x0 > w.x0 - 0.5 * c.size && c.x0 < w.x1 + 0.5 * c.size && (c.y - last_y).abs() < 0.6 * c.size.max(w.size) => {
                w.text.push(c.ch);
                w.x1 = w.x1.max(c.x1);
                if c.size > w.size {
                    (w.size, w.y) = (c.size, c.y);
                }
            }
            _ => out.push(Word { text: c.ch.to_string(), x0: c.x0, x1: c.x1, y: c.y, size: c.size, drawn: c.drawn }),
        }
        last_y = c.y;
    }
    out
}

/// Words on one baseline (give or take a script), left to right.
fn rows(mut w: Vec<Word>, fuel: &Fuel) -> Vec<Row> {
    w.sort_by(|a, b| b.size.total_cmp(&a.size));
    let mut lines: Vec<(f32, f32, Vec<Word>)> = Vec::new();
    for w in w {
        if !fuel.take(lines.len()) {
            break;
        }
        let near = |l: &(f32, f32, Vec<Word>)| {
            // A script sits up to half a line away, but only beside its base.
            let small = w.size < 0.85 * l.1;
            let reach = if small { 0.5 } else { 0.3 };
            (w.y - l.0).abs() < reach * l.1
        };
        match lines.iter_mut().filter(|l| near(l)).min_by(|a, b| (a.0 - w.y).abs().total_cmp(&(b.0 - w.y).abs())) {
            Some(l) => l.2.push(w),
            None => lines.push((w.y, w.size, vec![w])),
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let part = |(y, size, mut w): (f32, f32, Vec<Word>)| {
        w.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut parts: Vec<Vec<Word>> = Vec::new();
        let mut end = f32::MIN;
        for w in w {
            if w.x0 - end < 0.62 * size && !parts.is_empty() {
                end = end.max(w.x1);
                parts.last_mut().unwrap().push(w);
            } else {
                end = w.x1;
                parts.push(vec![w]);
            }
        }
        let parts = parts.into_iter().map(Part::of).collect();
        Row { y, size, parts }
    };
    lines.into_iter().map(part).collect()
}

/// "Table 3", "TABLE IV", "Table S2", "Tab. 1" at the start of a text.
fn label(t: &str) -> Option<String> {
    let t = t.trim_start();
    let rest = ["Table", "TABLE", "Tab.", "TAB."].iter().find_map(|p| t.strip_prefix(p))?;
    let gap = rest.len() - rest.trim_start().len();
    let rest = rest.trim_start();
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let n = &rest[..end];
    let number = |n: &str| !n.is_empty() && n.len() <= 3 && n.bytes().all(|c| c.is_ascii_digit());
    let roman = !n.is_empty() && n.len() <= 5 && n.bytes().all(|c| b"IVXL".contains(&c));
    // "Table 2.1", "Table A1", "Table 3Results" (a lost space).
    let digits = n.bytes().take_while(|c| c.is_ascii_digit()).count();
    let lettered = n.len() > 1 && n.as_bytes()[0].is_ascii_uppercase() && number(&n[1..]);
    if number(n) || roman || lettered {
        let more = rest[end..].strip_prefix('.').map_or(0, |r| r.bytes().take_while(|c| c.is_ascii_digit()).count());
        return Some(format!("Table {}", &rest[..end + if more > 0 { more + 1 } else { 0 }]));
    }
    (gap > 0 && digits > 0 && n.as_bytes().get(digits).is_some_and(u8::is_ascii_uppercase)).then(|| format!("Table {}", &n[..digits]))
}

#[derive(Clone, Copy, Debug)]
struct Rule {
    x0: f32,
    x1: f32,
    y: f32,
}

/// Horizontal lines, joined where they touch, and vertical ones as (x, y0, y1).
fn rules(shapes: &[Shape]) -> (Vec<Rule>, Vec<(f32, f32, f32)>) {
    let (mut h, mut v): (Vec<Rule>, Vec<(f32, f32, f32)>) = (Vec::new(), Vec::new());
    for s in shapes.iter().filter(|s| s.kind != Kind::Path) {
        let [x0, y0, x1, y1] = s.bbox;
        let (w, t) = (x1 - x0, y1 - y0);
        let visible = |c: Option<u32>| c.is_some_and(|c| c < 0xf8f8f8);
        if t < 3.0 && w > 4.0 {
            if visible(s.fill) || visible(s.stroke) {
                h.push(Rule { x0, x1, y: (y0 + y1) / 2.0 });
            }
        } else if w < 3.0 && t > 4.0 {
            v.push(((x0 + x1) / 2.0, y0, y1));
        } else if w > 20.0 && t < 400.0 && (visible(s.fill) || visible(s.stroke)) {
            // A box or a shaded band: its edges.
            h.push(Rule { x0, x1, y: y0 });
            h.push(Rule { x0, x1, y: y1 });
            if s.stroke.is_some() {
                v.push((x0, y0, y1));
                v.push((x1, y0, y1));
            }
        }
    }
    h.sort_by(|a, b| a.y.total_cmp(&b.y));
    // Same height first, then by place, so that pieces meet.
    let mut y = f32::MIN;
    for r in &mut h {
        if r.y - y < 1.2 {
            r.y = y;
        } else {
            y = r.y;
        }
    }
    h.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
    let mut out: Vec<Rule> = Vec::new();
    for r in h {
        match out.last_mut() {
            Some(o) if o.y == r.y && r.x0 <= o.x1 + 3.0 => o.x1 = o.x1.max(r.x1),
            _ => out.push(r),
        }
    }
    out.retain(|r| r.x1 - r.x0 > 12.0);
    (out, v)
}

/// A page whose text runs upwards or downwards, turned so that it reads
/// normally. Tables too wide for the page are printed like that.
pub(crate) fn turned(p: &Page) -> Option<(Page, i16)> {
    let n = p.chars.len();
    let count = |a: i16| p.chars.iter().filter(|c| (c.angle - a).abs() < 5).count();
    let a = [90, -90].into_iter().find(|&a| count(a) * 2 > n && n > 50)?;
    // Up the page: what was the bottom left corner becomes the top left one.
    let spin = |x: f32, y: f32| if a == 90 { (p.height - y, x) } else { (y, p.width - x) };
    let shape = |b: [f32; 4]| {
        let ((a, b), (c, d)) = (spin(b[0], b[1]), spin(b[2], b[3]));
        [a.min(c), b.min(d), a.max(c), b.max(d)]
    };
    let mut q = Page { width: p.height, height: p.width, ..Page::default() };
    let mut end: Option<(f32, f32)> = None;
    for c in p.chars.iter().filter(|c| (c.angle - a).abs() < 5) {
        // For such text x0 == x1; how long a glyph is shows where the next starts.
        let (x, y) = spin(c.x0, c.y);
        let w = 0.5 * c.size;
        let mut d = Char { x0: x, x1: x + w, y, angle: 0, ..*c };
        if let (Some((px, py)), Some(l)) = (end, q.chars.last_mut()) {
            if (py - y).abs() < 1.0 && x > px {
                let room = x - px;
                l.x1 = px + if c.gap == Gap::None { room } else { (room - 0.25 * c.size).max(0.3 * room).min(w * 1.3) };
            }
        }
        d.gap = c.gap;
        end = Some((x, y));
        q.chars.push(d);
    }
    q.shapes = p.shapes.iter().map(|s| Shape { bbox: shape(s.bbox), ..*s }).collect();
    Some((q, a))
}

/// All tables of a document, by page: those with a caption and those without.
pub fn all(pages: &[Page]) -> Vec<Vec<Table>> {
    let under = under(pages);
    crate::blocks::each(pages.len(), |k| crate::blocks::page_tables(&pages[k], under))
}

/// Do the captions of this document stand below their tables?
pub(crate) fn under(pages: &[Page]) -> bool {
    // A journal sets all captions on the same side of the table: ask those that
    // have a table on one side only.
    let votes = crate::blocks::each(pages.len(), |k| turned(&pages[k]).map_or_else(|| side(&pages[k]), |q| side(&q.0)));
    votes.iter().sum::<i32>() < 0
}

/// How many captions stand above their table, less those that stand below.
fn side(p: &Page) -> i32 {
    let all = words(&p.chars);
    let (h, _) = rules(&p.shapes);
    let mut n = 0;
    let fuel = Fuel::new(p);
    for c in captions(&all, &fuel) {
        if !fuel.take(h.len()) {
            break;
        }
        let over = |r: &&Rule| r.x1 - r.x0 > 60.0 && r.x0 < c.x0 + 40.0 && r.x1 > c.x0 + 40.0;
        // Right above, with nothing in between; or below the rest of the caption.
        let up = h.iter().filter(over).any(|r| r.y < c.y - 0.5 * c.size && c.y - r.y < 3.2 * c.size && fuel.take(all.len()) && !all.iter().any(|w| w.y > r.y + 1.0 && w.y < c.y - 0.5 * c.size && w.x0 < r.x1 && w.x1 > r.x0));
        let down = h.iter().filter(over).any(|r| r.y > c.y && r.y - c.y < 6.0 * c.size);
        n += down as i32 - up as i32;
    }
    n
}

/// All tables with a caption on this page; `under`: captions stand below.
pub fn tables(p: &Page, under: bool) -> Vec<Table> {
    if let Some((q, a)) = turned(p) {
        let back = |b: [f32; 4]| {
            let f = |x: f32, y: f32| if a == 90 { (y, p.height - x) } else { (p.width - y, x) };
            let ((a, b), (c, d)) = (f(b[0], b[1]), f(b[2], b[3]));
            [a.min(c), b.min(d), a.max(c), b.max(d)]
        };
        let mut t = upright(&q, under);
        for t in &mut t {
            t.bbox = back(t.bbox);
            t.cells.iter_mut().for_each(|c| c.bbox = back(c.bbox));
        }
        return t;
    }
    upright(p, under)
}

/// Where a caption starts.
struct Caption {
    label: String,
    text: String,
    x0: f32,
    x1: f32,
    y: f32,
    size: f32,
}

fn captions(all: &[Word], fuel: &Fuel) -> Vec<Caption> {
    let mut captions: Vec<Caption> = Vec::new();
    for (k, w) in all.iter().enumerate() {
        if !(w.text.starts_with("Tab") || w.text.starts_with("TAB")) {
            continue;
        }
        if !fuel.take(2 * all.len()) {
            break;
        }
        // The words after it on the same line, as they were drawn.
        let mut text = w.text.clone();
        let mut x1 = w.x1;
        for n in &all[k + 1..] {
            if (n.y - w.y).abs() >= 0.5 * w.size || n.x0 <= x1 - w.size || n.x0 >= x1 + 2.5 * w.size {
                break;
            }
            text.push(' ');
            text.push_str(&n.text);
            x1 = n.x1;
        }
        let Some(label) = label(&text) else { continue };
        // In running text there is a word right before it on the line, and a
        // mention goes on in lower case: "Table 2 shows".
        if all.iter().any(|o| (o.y - w.y).abs() < 0.3 * w.size && o.x1 <= w.x0 + 1.0 && o.x1 > w.x0 - 1.2 * w.size) {
            continue;
        }
        let after = text.split_whitespace().nth(2).unwrap_or("");
        let number = text.split_whitespace().nth(1).unwrap_or("");
        let lone = number.contains(['.', ':', '|', '-', '—', '–']);
        if !lone && after.starts_with(|c: char| c.is_lowercase() || matches!(c, ')' | ',' | ';')) || number.ends_with([')', ',', ';']) {
            continue;
        }
        captions.push(Caption { label, text, x0: w.x0, x1, y: w.y, size: w.size });
    }
    captions
}

fn upright(p: &Page, under: bool) -> Vec<Table> {
    let all = words(&p.chars);
    let (h, v) = rules(&p.shapes);
    let fuel = Fuel::new(p);
    let captions = captions(&all, &fuel);
    let mut out: Vec<Table> = Vec::new();
    for (k, c) in captions.iter().enumerate() {
        if !fuel.take(captions.len() + 4 * h.len()) {
            break;
        }
        let others: Vec<f32> = captions.iter().enumerate().filter(|(j, o)| *j != k && o.x0 < c.x1.max(c.x0 + 60.0) && o.x1 > c.x0 - 10.0).map(|(_, o)| o.y).collect();
        let below = others.iter().copied().filter(|&y| y > c.y + 2.0).fold(p.height, f32::min);
        let above = others.iter().copied().filter(|&y| y < c.y - 2.0).fold(0.0, f32::max);
        let look = |up: bool| ruled(c, &h, &all, if up { above } else { below }, up, &fuel);
        let found = look(under)
            .or_else(|| look(!under))
            .or_else(|| beside(c, &h, &all, &fuel))
            .map(|(b, lines)| (b, Some(lines)))
            .or_else(|| open(c, &all, below, &fuel).map(|b| (b, None)));
        if std::env::var_os("FAST_PDF_EXTRACTOR_TABLES").is_some() {
            eprintln!("caption {:?} at {:.0},{:.0}: {:?}", c.text, c.x0, c.y, found);
        }
        let Some((b, lines)) = found else { continue };
        if out.iter().any(|t| overlap(&t.bbox, &b) > 0.5) {
            continue;
        }
        if let Some(t) = build(c, b, &lines.unwrap_or_default(), &h, &v, &all, &fuel) {
            out.push(t);
        }
    }
    out
}

fn overlap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let w = a[2].min(b[2]) - a[0].max(b[0]);
    let h = a[3].min(b[3]) - a[1].max(b[1]);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / ((a[2] - a[0]) * (a[3] - a[1])).min((b[2] - b[0]) * (b[3] - b[1])).max(1.0)
}

fn inside(all: &[Word], b: &[f32; 4], fuel: &Fuel) -> Vec<Word> {
    if !fuel.take(all.len()) {
        return Vec::new();
    }
    all.iter().filter(|w| w.y > b[1] && w.y <= b[3] + 0.2 * w.size && (w.x0 + w.x1) / 2.0 > b[0] - 2.0 && (w.x0 + w.x1) / 2.0 < b[2] + 2.0).cloned().collect()
}

/// Is this the running text of a page rather than rows of a table?
fn prose(r: &[Row], width: f32) -> bool {
    let long = r.iter().filter(|r| r.parts.len() == 1 && r.parts[0].x1 - r.parts[0].x0 > 0.8 * width && r.parts[0].text.len() > 40).count();
    // The two columns of a page also have a gap between them.
    let twin = r.iter().filter(|r| r.parts.len() == 2 && r.parts.iter().all(|p| p.x1 - p.x0 > 0.4 * width && p.text.len() > 25)).count();
    r.len() >= 3 && (long + twin) * 2 > r.len()
}

/// The table marked by lines next to a caption: its box and the heights of the
/// lines that go all the way across.
fn ruled(c: &Caption, h: &[Rule], all: &[Word], limit: f32, up: bool, fuel: &Fuel) -> Option<([f32; 4], Vec<f32>)> {
    let wide = |r: &Rule| r.x1 - r.x0 > 60.0;
    let ok = |r: &Rule| {
        let right_side = if up { r.y < c.y - 0.5 * c.size && r.y > limit } else { r.y > c.y - 0.2 * c.size && r.y < limit };
        right_side && wide(r) && r.x0 < c.x0.max(c.x1 - 20.0) + 30.0 && r.x1 > c.x0 + 5.0
    };
    // The nearest line, unless too much stands between it and the caption.
    let first = if up { h.iter().rev().find(|r| ok(r)) } else { h.iter().find(|r| ok(r)) }?;
    let far = (first.y - c.y).abs();
    if far > if up { 40.0 } else { 16.0 * c.size } {
        return None;
    }
    chain(first, h.iter().filter(|r| ok(r) && if up { r.y < first.y - 1.0 } else { r.y > first.y + 1.0 }).collect(), all, up, fuel)
}

/// A narrow caption in the margin with the table to its right.
fn beside(c: &Caption, h: &[Rule], all: &[Word], fuel: &Fuel) -> Option<([f32; 4], Vec<f32>)> {
    let first = h.iter().find(|r| (r.y - c.y).abs() < 2.5 * c.size && r.x0 > c.x1 - 4.0 && r.x0 < c.x1 + 60.0 && r.x1 - r.x0 > 120.0)?;
    chain(first, h.iter().filter(|r| r.y > first.y + 1.0).collect(), all, false, fuel)
}

/// Goes from line to line of the same width as long as a table lies between.
fn chain(first: &Rule, mut next: Vec<&Rule>, all: &[Word], up: bool, fuel: &Fuel) -> Option<([f32; 4], Vec<f32>)> {
    let same = |r: &Rule| (r.x0 - first.x0).abs() < 14.0 && (r.x1 - first.x1).abs() < 14.0;
    if up {
        next.reverse();
    }
    let mut ys = vec![first.y];
    for r in next.into_iter().filter(|r| same(r)) {
        let (a, b) = (ys[ys.len() - 1].min(r.y), ys[ys.len() - 1].max(r.y));
        let part = rows(inside(all, &[first.x0, a, first.x1, b], fuel), fuel);
        // After head and body the table may be over, and the next line of this
        // width be the foot of the page: there only cells will do.
        let wordy = part.iter().filter(|r| r.parts.iter().all(|p| p.words.len() >= 5 && p.text.len() > 28)).count();
        if prose(&part, first.x1 - first.x0) || ys.len() >= 3 && part.len() >= 4 && wordy * 2 > part.len() {
            break;
        }
        ys.push(r.y);
    }
    ys.sort_by(f32::total_cmp);
    if ys.len() < 2 || rows(inside(all, &[first.x0, ys[0], first.x1, ys[ys.len() - 1]], fuel), fuel).len() < 2 {
        return None;
    }
    Some(([first.x0, ys[0], first.x1, ys[ys.len() - 1]], ys))
}

/// A table without lines: rows of several parts right below the caption.
fn open(c: &Caption, all: &[Word], limit: f32, fuel: &Fuel) -> Option<[f32; 4]> {
    let zone = [c.x0 - 6.0, c.y + 0.3 * c.size, c.x1.max(c.x0 + 180.0) + 6.0, limit.min(c.y + 600.0)];
    let list = rows(inside(all, &zone, fuel), fuel);
    let mut from = None;
    let mut b = [f32::MAX, 0.0, f32::MIN, 0.0];
    let (mut last, mut misses, mut n) = (c.y, 0, 0);
    for r in &list {
        if r.y - last > 4.0 * c.size {
            break;
        }
        if r.parts.len() >= 2 && !(r.parts.len() == 2 && r.parts.iter().all(|p| p.text.len() > 40)) {
            from.get_or_insert(r.y - r.size);
            (misses, n) = (0, n + 1);
            for p in &r.parts {
                b = [b[0].min(p.x0), 0.0, b[2].max(p.x1), r.y + 0.3 * r.size];
            }
        } else if from.is_some() {
            misses += 1;
            if misses > 2 {
                break;
            }
        } else if r.y - c.y > 8.0 * c.size {
            break;
        }
        last = r.y;
    }
    (n >= 3).then(|| [b[0], from.unwrap_or(0.0), b[2], b[3]])
}

fn build(c: &Caption, mut b: [f32; 4], lines: &[f32], h: &[Rule], v: &[(f32, f32, f32)], all: &[Word], fuel: &Fuel) -> Option<Table> {
    let mut list = rows(inside(all, &b, fuel), fuel);
    // A caption inside its own box is not a row.
    list.retain(|r| !((r.y - c.y).abs() < 1.0 && b[1] < c.y));
    // Each line of text is compared with every line drawn, a few times over.
    if list.len() < 2 || !fuel.take(list.len().saturating_mul(3 * h.len() + lines.len())) {
        return None;
    }
    // Headings end at the second full line, if there is something above it.
    let split = lines.iter().copied().skip(1).find(|&y| list.iter().any(|r| r.y < y + 0.5) && list.iter().any(|r| r.y > y + 1.0));
    let head = split.map_or(0, |y| list.iter().take_while(|r| r.y < y + 0.5).count());
    let head = if head * 2 > list.len() + 2 { 0 } else { head };
    // Labels with lines of their own make a column only where rows are then
    // seen to be centred on them: elsewhere such lines are group headings.
    let column = |x: f32, cuts: &[f32]| cuts.iter().take_while(|&&s| s < x).count();
    let beside = columns(&list[head..], &b, v, true).filter(|cuts| {
        let placed: Vec<Vec<(usize, usize, Part)>> = list.iter().map(|r| r.parts.iter().cloned().flat_map(|p| split_at(p, cuts)).map(|p| (column(p.x0 + 1.0, cuts), column(p.x1 - 1.0, cuts).max(column(p.x0 + 1.0, cuts)), p)).collect()).collect();
        centred(&list, &placed, head).is_some()
    });
    // A frame around a plain list is a table of one column.
    let cuts = match beside.or_else(|| columns(&list[head..], &b, v, false)) {
        Some(c) => c,
        None if !lines.is_empty() => Vec::new(),
        None => return None,
    };
    let cols = cuts.len() + 1;
    for r in &mut list {
        r.parts = std::mem::take(&mut r.parts).into_iter().flat_map(|p| split_at(p, &cuts)).collect();
    }
    // Notes under the last line but inside the frame.
    while list.len() > head + 2 {
        let r = &list[list.len() - 1];
        let note = r.parts.len() == 1 && r.parts[0].text.len() > 40 && r.parts[0].x1 - r.parts[0].x0 > 0.5 * (b[2] - b[0]) && cuts.iter().filter(|&&c| r.parts[0].x0 < c && c < r.parts[0].x1).count() > 0;
        if !note {
            break;
        }
        // It is no part of the table, and so stays in the text of the page.
        b[3] = r.y - 0.8 * r.size;
        list.pop();
    }
    let col = |x: f32| cuts.iter().take_while(|&&s| s < x).count();

    // Each line of text as (first column, last column, part).
    let place = |r: &Row| -> Vec<(usize, usize, Part)> {
        r.parts.iter().map(|p| (col(p.x0 + 1.0), col(p.x1 - 1.0).max(col(p.x0 + 1.0)), p.clone())).collect()
    };
    let placed: Vec<Vec<(usize, usize, Part)>> = list.iter().map(place).collect();
    let mut starts = row_starts(&list, &placed, head, &b, h);
    // Without a caption there is no saying how cells wrap; in tables of
    // figures every line is a row, but for what goes on in small letters.
    if c.label.is_empty() && placed.iter().skip(head).filter(|r| r.iter().any(|p| p.0 > 0 && numeric(&p.2.text))).count() * 2 > placed.len() - head.min(placed.len()) {
        for k in head + 1..placed.len() {
            starts[k] = starts[k] || !placed[k].iter().all(|p| p.2.text.starts_with(|c: char| c.is_lowercase() || c == '('));
        }
    }
    // Only where that joins lines: what already goes together stays so.
    if let Some(runs) = centred(&list, &placed, head).filter(|r| r.iter().zip(&starts[head..]).all(|(&new, &old)| old || !new)) {
        starts[head..].copy_from_slice(&runs);
    }
    let mut cells: Vec<Cell> = Vec::new();
    let mut row = 0;
    let mut header = 0;
    for (k, parts) in placed.into_iter().enumerate() {
        if k > 0 && starts[k] {
            row += 1;
        }
        if k < head {
            header = row + 1;
        }
        let r = &list[k];
        for (from, to, p) in parts {
            let bbox = [p.x0, r.y - 0.8 * r.size, p.x1, r.y + 0.2 * r.size];
            // The next line of a cell that is already there.
            // The next line of a cell that is already there.
            match cells.iter_mut().rev().take_while(|c| c.row == row).find(|c| c.col <= to && c.col + c.colspan > from) {
                Some(c) => {
                    if !c.text.ends_with('-') {
                        c.text.push(' ');
                    }
                    c.text.push_str(&p.text);
                    let end = (c.col + c.colspan).max(to + 1);
                    c.col = c.col.min(from);
                    c.colspan = end - c.col;
                    c.bbox = [c.bbox[0].min(bbox[0]), c.bbox[1].min(bbox[1]), c.bbox[2].max(bbox[2]), c.bbox[3].max(bbox[3])];
                }
                None => cells.push(Cell { row, col: from, colspan: to - from + 1, text: p.text, bbox }),
            }
        }
    }
    one_each(&mut cells);
    Some(Table { label: c.label.clone(), caption: c.text.clone(), bbox: b, rows: row + 1, cols, header, cells })
}

/// Sorts the cells. A part across columns can make two of them start at one
/// place, where only one of their texts would be seen: they are one.
fn one_each(cells: &mut Vec<Cell>) {
    cells.sort_by_key(|c| (c.row, c.col));
    cells.dedup_by(|b, a| {
        let same = (a.row, a.col) == (b.row, b.col);
        if same {
            a.text.push(' ');
            a.text.push_str(&b.text);
            a.colspan = a.colspan.max(b.colspan);
            a.bbox = [a.bbox[0].min(b.bbox[0]), a.bbox[1].min(b.bbox[1]), a.bbox[2].max(b.bbox[2]), a.bbox[3].max(b.bbox[3])];
        }
        same
    });
}

/// Takes a part apart where a cut falls between two of its words. Headings
/// that really span columns keep their words close together across the cut.
fn split_at(p: Part, cuts: &[f32]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut now: Vec<Word> = Vec::new();
    for w in p.words {
        if let Some(l) = now.last() {
            let gap = w.x0 - l.x1;
            if gap > 0.2 * w.size && cuts.iter().any(|&c| l.x1 <= c + 0.5 && c - 0.5 <= w.x0) {
                out.push(Part::of(std::mem::take(&mut now)));
            }
        }
        now.push(w);
    }
    out.push(Part::of(now));
    out
}

/// Where to cut between columns: strips hardly any row crosses.
fn columns(body: &[Row], b: &[f32; 4], v: &[(f32, f32, f32)], labels: bool) -> Option<Vec<f32>> {
    const FINE: f32 = 2.0; // steps per point
    // Pages end at 14,400 points, 200 inches.
    let width = Some(b[2] - b[0]).filter(|w| *w < 100_000.0)?;
    let width = (width.max(1.0) * FINE).ceil() as usize + 1;
    // Lines with one part only (group headings, notes) say nothing.
    let many: Vec<&Row> = body.iter().filter(|r| r.parts.len() >= 2).collect();
    let one = labels && many.len() == 1 && many[0].parts.len() >= 4;
    let used: Vec<&Row> = if many.len() >= 2 || one { many } else { body.iter().collect() };
    let size = used.iter().map(|r| r.size).sum::<f32>() / used.len().max(1) as f32;
    let mut cover = vec![0u32; width];
    for r in &used {
        // Word by word: a narrow gap at the same place in many rows is a column too.
        let mut upto = 0;
        for w in r.parts.iter().flat_map(|p| &p.words) {
            let from = (((w.x0 - b[0]).max(0.0) * FINE) as usize).max(upto);
            upto = ((((w.x1 - b[0]).max(0.0)) * FINE) as usize + 1).min(width).max(upto);
            for c in &mut cover[from.min(upto)..upto] {
                *c += 1;
            }
        }
    }
    let allowed = used.len() as u32 / 12;
    // Does this file draw its blanks? Then a gap without one is no word space.
    let gaps = || used.iter().flat_map(|r| &r.parts).flat_map(|p| p.words.windows(2)).filter(|w| w[1].x0 - w[0].x1 > 0.15 * w[1].size);
    let (drawn, total) = (gaps().filter(|w| w[1].drawn).count(), gaps().count());
    let draws = drawn * 2 > total;
    let mut cuts = Vec::new();
    let mut i = 0;
    while i < width {
        if cover[i] > allowed {
            i += 1;
            continue;
        }
        let from = i;
        while i < width && cover[i] <= allowed {
            i += 1;
        }
        // Labels set beside the middle of their rows have lines of their own,
        // in what is a strip of white between the other lines: a column too.
        let (x0, x1) = (b[0] + from as f32 / FINE, b[0] + i as f32 / FINE);
        if labels && x1 - x0 > 2.0 * size && i < width {
            let lone = || body.iter().filter(|r| r.parts.len() == 1 && r.parts[0].x0 >= x0 - 1.0 && r.parts[0].x1 <= x1 - 0.6 * size).map(|r| &r.parts[0]);
            let (l, r) = lone().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.x0), m.1.max(p.x1)));
            // They stand over each other, as a column does.
            if lone().count() >= 2 && lone().all(|p| lone().all(|q| p.x0 < q.x1 && q.x0 < p.x1)) {
                if from > 0 && l - x0 > 0.6 * size {
                    cuts.push((x0 + l) / 2.0);
                }
                cuts.push((r + x1) / 2.0);
                continue;
            }
        }
        // Not at the edges: something must stand on both sides.
        if from == 0 || i == width {
            continue;
        }
        // The narrower the strip, the more rows must bear it out.
        let bear = used.iter().filter(|r| r.parts.iter().any(|p| p.x0 < x0 && p.x1 > x1) || r.parts.windows(2).any(|w| w[0].x1 <= x0 + 1.0 && w[1].x0 >= x1 - 1.0)).count();
        let need = match (x1 - x0) / size {
            w if w > 1.0 => 1,
            w if w > 0.6 => 2,
            w if w > 0.5 => 8,
            _ => usize::MAX,
        };
        let moved = || {
            let across = || used.iter().flat_map(|r| &r.parts).flat_map(|p| p.words.windows(2)).filter(|w| w[0].x1 <= x0 + 1.0 && w[1].x0 >= x1 - 1.0);
            let (n, bare) = (across().count(), across().filter(|w| !w[1].drawn).count());
            draws && x1 - x0 > 0.15 * size && bare >= 2 && bare * 10 >= n * 8
        };
        if bear >= need || moved() {
            // Past the labels that have lines of their own.
            let reach = body.iter().filter(|r| r.parts.len() == 1 && r.parts[0].x0 < x0 && r.parts[0].x1 < x1 - 0.3 * size).fold((x0 + x1) / 2.0, |m, r| m.max((r.parts[0].x1 + x1) / 2.0));
            cuts.push(reach);
        }
    }
    // Drawn separators count even where the text leaves no strip.
    for &(x, y0, y1) in v {
        if x > b[0] + 4.0 && x < b[2] - 4.0 && y1 - y0 > 0.5 * (b[3] - b[1]) && !cuts.iter().any(|c| (c - x).abs() < 8.0) {
            cuts.push(x);
        }
    }
    cuts.sort_by(f32::total_cmp);
    (!cuts.is_empty() && cuts.len() < COLS).then_some(cuts)
}

/// Which lines of text begin a new row, and which go on with the one before.
fn row_starts(list: &[Row], placed: &[Vec<(usize, usize, Part)>], head: usize, b: &[f32; 4], h: &[Rule]) -> Vec<bool> {
    let n = list.len();
    let mut s = vec![true; n];
    // Is there a line across (most of) the table between two text lines?
    let ruled = |k: usize| {
        let (a, z) = (list[k - 1].y - 0.2 * list[k - 1].size, list[k].y - 0.4 * list[k].size);
        let w: f32 = h.iter().filter(|r| r.y > a && r.y < z && r.x0 > b[0] - 8.0 && r.x1 < b[2] + 8.0).map(|r| r.x1 - r.x0).sum();
        w > 0.7 * (b[2] - b[0])
    };
    let lines = (head + 1..n).filter(|&k| ruled(k)).count();
    if lines >= 2 && lines * 3 >= n - head {
        // Every row is ruled off: nothing to guess.
        for k in head + 1..n {
            s[k] = ruled(k);
        }
    } else {
        // Lines of one cell are closer together than rows, if rows are apart.
        let mut d: Vec<f32> = (head + 1..n).map(|k| list[k].y - list[k - 1].y).collect();
        d.sort_by(f32::total_cmp);
        let tight = d.get(d.len() / 10).copied().unwrap_or(0.0);
        let wide = d.iter().filter(|&&x| x > 1.18 * tight).count();
        let apart = d.len() >= 4 && wide * 5 >= d.len() && wide < d.len();
        let cols = placed.iter().flatten().map(|p| p.1 + 1).max().unwrap_or(1);
        let mut edge = vec![f32::MIN; cols];
        for p in placed[head..].iter().flatten().filter(|p| p.0 == p.1) {
            edge[p.0] = edge[p.0].max(p.2.x1);
        }
        let most = list[head..].iter().map(|r| r.parts.len()).max().unwrap_or(2);
        for k in head + 1..n {
            let gap = list[k].y - list[k - 1].y;
            let now = &placed[k];
            let first = now.iter().find(|p| p.0 == 0);
            let low = |p: &Part| p.text.starts_with(|c: char| c.is_lowercase() || matches!(c, '(' | ')' | '%' | '–' | '±'));
            let all_low = now.iter().all(|p| low(&p.2));
            // A cell goes on only where its next word did not fit above.
            let fitted = now.iter().any(|p| p.0 == p.1 && placed[k - 1].iter().any(|a| {
                let w = &p.2.words[0];
                a.0 == p.0 && a.1 == p.1 && !a.2.text.ends_with(['-', ',']) && a.2.x1 + 0.3 * w.size + w.x1 - w.x0 < edge[p.0] - w.size
            }));
            let label = first.is_some_and(|p| !low(&p.2));
            s[k] = if ruled(k) || apart && gap > 1.12 * tight || fitted && label {
                true
            } else if apart {
                // Close to the line above: a new row only if it is complete.
                now.len() >= placed[k - 1].len().max(2) && first.is_some_and(|p| !low(&p.2)) && now.len() * 2 > most
            } else {
                match first {
                    None => !(all_low || now.len() == 1),
                    Some(p) => !(low(&p.2) && now.len() < 2),
                }
            };
        }
    }
    // Headings: one row per level; a level ends where a line is drawn.
    for k in 1..head {
        let spans = placed[k - 1].iter().any(|p| p.1 > p.0);
        let (a, z) = (list[k - 1].y, list[k].y - 0.4 * list[k].size);
        let line = h.iter().any(|r| r.y > a && r.y < z && r.x0 > b[0] - 8.0 && r.x1 < b[2] + 8.0);
        s[k] = line || spans;
    }
    s
}

/// Rows whose cells are set in the middle of their height: a cell of several
/// lines, the others beside its middle. No row is set apart then, but each
/// line with several cells has as many lines above its middle as below. Gives
/// where the rows begin, from line `head` on, if that holds for all of them.
fn centred(list: &[Row], placed: &[Vec<(usize, usize, Part)>], head: usize) -> Option<Vec<bool>> {
    let n = list.len();
    if placed[head..].iter().flatten().any(|p| p.1 > p.0) {
        return None;
    }
    let full: Vec<usize> = (head..n).filter(|&k| placed[k].iter().any(|p| p.0 != placed[k][0].0)).collect();
    // Without a line above the first, cells are set at the top of their rows.
    if *full.first()? == head {
        return None;
    }
    let mut starts = vec![false; n - head];
    let mut from = head;
    for (i, &k) in full.iter().enumerate() {
        if from > k {
            return None;
        }
        let want = 2.0 * list[k].y - list[from].y;
        let next = full.get(i + 1).copied().unwrap_or(n);
        let to = (k..next).find(|&j| (list[j].y - want).abs() < 0.22 * list[k].size)?;
        if (from + 1..=to).any(|j| list[j].y - list[j - 1].y > 1.8 * list[j].size) {
            return None;
        }
        starts[from - head] = true;
        from = to + 1;
    }
    (from == n).then_some(starts)
}

/// A figure, an amount or what stands for none.
fn numeric(t: &str) -> bool {
    let t = t.trim();
    let digits = t.chars().filter(|c| c.is_numeric()).count();
    let other = t.chars().filter(|c| c.is_alphabetic()).count();
    matches!(t, "-" | "–" | "—" | "n/a" | "N/A") || digits > 0 && other <= 3 && digits >= other || matches!(t, "$" | "€" | "£" | "RM")
}

/// What the rows and columns hold, to tell a table from text set in columns.
/// `ruled`: lines drawn around it say so already.
fn plausible(t: &Table, ruled: bool) -> bool {
    if t.rows < 2 || t.cols < 2 || t.cells.len() < 4 || t.cols > 40 {
        return false;
    }
    let filled = t.cells.iter().filter(|c| !c.text.is_empty()).count();
    let long = t.cells.iter().filter(|c| c.text.len() > 80).count();
    let mut lengths: Vec<usize> = t.cells.iter().filter(|c| !c.text.is_empty()).map(|c| c.text.chars().count()).collect();
    lengths.sort_unstable();
    let median = lengths.get(lengths.len() / 2).copied().unwrap_or(0);
    let body = t.cells.iter().filter(|c| c.row >= t.header.max(1) && c.col > 0 && !c.text.is_empty());
    let (mut all, mut numbers) = (0, 0);
    for c in body {
        all += 1;
        numbers += numeric(&c.text) as usize;
    }
    let leaders = t.cells.iter().filter(|c| c.text.contains("....") || c.text.contains(". . .")).count();
    let letters: usize = lengths.iter().sum();
    // A form to fill in: ruled, its columns named and most rows still empty.
    let form = ruled && t.cols >= 3 && t.rows >= 3 && t.cells.iter().filter(|c| c.row == 0 && !c.text.is_empty()).map(|c| c.colspan).sum::<usize>() * 5 >= t.cols * 4;
    // Charts have figures along their edges and little inside.
    if leaders * 4 > t.rows || letters < 2 * filled || median > 45 || long * 8 > t.cells.len() || !form && filled * 10 < t.rows * t.cols * 4 {
        return false;
    }
    // The first column of a list holds its markers.
    let marks = t.cells.iter().filter(|c| c.col == 0 && crate::blocks::is_marker(&c.text)).count();
    if t.cols == 2 && marks * 2 > t.rows {
        return false;
    }
    // Section numbers and titles before page numbers: a table of contents.
    let last: Vec<u32> = t.cells.iter().filter(|c| c.col + 1 == t.cols).filter_map(|c| c.text.parse().ok()).collect();
    if !ruled && t.cols <= 3 && last.len() >= 3 && last.len() * 10 >= t.rows * 8 && last.windows(2).all(|w| w[0] <= w[1]) && last[last.len() - 1] < 2000 {
        return false;
    }
    let figures = all >= 2 && numbers * 10 >= all * 6;
    if ruled {
        form || filled * 2 >= t.rows * t.cols || figures && filled * 3 >= t.rows * t.cols
    } else {
        figures && t.rows >= 3 || t.cols >= 3 && t.rows >= 4 && median <= 28 && long == 0 && filled * 10 >= t.rows * t.cols * 7
    }
}

/// Pictures in a good part of the box: a figure, not a table.
pub(crate) fn pictured(p: &Page, b: &[f32; 4], cells: usize) -> bool {
    // Charts made of thousands of little shapes: a table has a few for a cell.
    let inside = |s: &&Shape| s.bbox[0] >= b[0] && s.bbox[2] <= b[2] && s.bbox[1] >= b[1] && s.bbox[3] <= b[3];
    if p.shapes.len() > 100 + 6 * cells && p.shapes.iter().filter(inside).count() > 100 + 6 * cells {
        return true;
    }
    let area: f32 = p.pictures.iter().take(2000).map(|x| (x.bbox[2].min(b[2]) - x.bbox[0].max(b[0])).max(0.0) * (x.bbox[3].min(b[3]) - x.bbox[1].max(b[1])).max(0.0)).sum();
    // The one picture behind a scanned page says nothing.
    area > 0.15 * (b[2] - b[0]) * (b[3] - b[1]) && !p.pictures.iter().any(|x| (x.bbox[2] - x.bbox[0]) * (x.bbox[3] - x.bbox[1]) > 0.7 * p.width * p.height)
}

/// Tables whose lines say where their cells are, or where they start and end:
/// no caption is needed. `taken` are the boxes of tables already found.
pub(crate) fn drawn(p: &Page, chars: &[Placed], taken: &[[f32; 4]]) -> Vec<Table> {
    let (h, v) = rules(&p.shapes);
    let mut out: Vec<Table> = Vec::new();
    if h.len() < 2 || h.len() > 4000 || v.len() > 4000 || chars.is_empty() {
        return out;
    }
    let fuel = Fuel::new(p);
    let all: Vec<Word> = chars.iter().map(|&(text, x0, x1, y, size, drawn)| Word { text: text.to_string(), x0, x1, y, size, drawn }).collect();
    let free = |b: &[f32; 4], out: &[Table]| !taken.iter().chain(out.iter().map(|t| &t.bbox)).any(|t| overlap(t, b) > 0.2);
    // Grids: lines that cross each other hang together.
    let mut parent: Vec<usize> = (0..h.len() + v.len()).collect();
    fn root(parent: &mut [usize], mut k: usize) -> usize {
        while parent[k] != k {
            parent[k] = parent[parent[k]];
            k = parent[k];
        }
        k
    }
    if fuel.take(h.len() * v.len()) {
        for (j, &(x, y0, y1)) in v.iter().enumerate() {
            for (i, r) in h.iter().enumerate() {
                if x >= r.x0 - 3.0 && x <= r.x1 + 3.0 && r.y >= y0 - 3.0 && r.y <= y1 + 3.0 {
                    let (a, b) = (root(&mut parent, i), root(&mut parent, h.len() + j));
                    parent[a] = b;
                }
            }
        }
        let mut groups: std::collections::BTreeMap<usize, (Vec<usize>, Vec<usize>)> = std::collections::BTreeMap::new();
        for i in 0..h.len() {
            groups.entry(root(&mut parent, i)).or_default().0.push(i);
        }
        for j in 0..v.len() {
            groups.entry(root(&mut parent, h.len() + j)).or_default().1.push(j);
        }
        for (hs, vs) in groups.values().filter(|g| g.0.len() >= 2 && !g.1.is_empty()).take(50) {
            if let Some(t) = grid(p, &h, &v, hs, vs, &all, &fuel) {
                if free(&t.bbox, &out) && plausible(&t, true) && !pictured(p, &t.bbox, t.rows * t.cols) {
                    out.push(t);
                }
            }
        }
    }
    // Lines across only: rules of one width, one above the other.
    let mut used = vec![false; h.len()];
    for k in 0..h.len() {
        let first = h[k];
        if used[k] || first.x1 - first.x0 < 100.0 || !fuel.take(h.len()) {
            continue;
        }
        let same: Vec<usize> = (k..h.len()).filter(|&j| (h[j].x0 - first.x0).abs() < 8.0 && (h[j].x1 - first.x1).abs() < 8.0).collect();
        same.iter().for_each(|&j| used[j] = true);
        if same.len() < 2 || same.len() > 200 {
            continue;
        }
        let Some((b, ys)) = chain(&first, same[1..].iter().map(|&j| &h[j]).collect(), &all, false, &fuel) else { continue };
        if b[3] - b[1] > 0.95 * p.height || !free(&b, &out) {
            continue;
        }
        let c = Caption { label: String::new(), text: String::new(), x0: b[0], x1: b[0], y: f32::MIN, size: all.first().map_or(10.0, |w| w.size) };
        if let Some(mut t) = build(&c, b, &ys, &h, &v, &all, &fuel) {
            if let Some(higher) = headed(&t, b, &all, &fuel) {
                if let Some(u) = build(&c, higher, &ys, &h, &v, &all, &fuel).filter(|u| u.cols == t.cols) {
                    t = u;
                }
            }
            if (ys.len() >= 3 && plausible(&t, true) && t.cells.iter().all(|c| c.text.len() < 200) || plausible(&t, false)) && !headline(&t.bbox, &all, &fuel) && !pictured(p, &t.bbox, t.rows * t.cols) {
                out.push(t);
            }
        }
    }
    out
}

/// Lines of one width also frame the head of an article: title, authors and
/// addresses, each a line of its own across the box. A table has few of those.
fn headline(b: &[f32; 4], all: &[Word], fuel: &Fuel) -> bool {
    let r = rows(inside(all, b, fuel), fuel);
    // Wide and in the middle: the wrapped lines of one column are neither.
    let wide = |p: &Part| p.x1 - p.x0 > 0.4 * (b[2] - b[0]) && (p.x0 + p.x1 - b[0] - b[2]).abs() < 0.24 * (b[2] - b[0]);
    let across = r.iter().filter(|r| r.parts.len() == 1 && wide(&r.parts[0])).count();
    across >= 3 && across * 5 >= r.len() * 2
}

/// The box with the line above it, if that names columns: short parts, each
/// standing over one of them.
fn headed(t: &Table, b: [f32; 4], all: &[Word], fuel: &Fuel) -> Option<[f32; 4]> {
    let size = all.first()?.size.min(12.0);
    let zone = [b[0], b[1] - 2.2 * size, b[2], b[1] - 0.1];
    let above = rows(inside(all, &zone, fuel), fuel);
    let r = above.last()?;
    // Where each column has its text.
    let mut columns = vec![(f32::MAX, f32::MIN); t.cols];
    for c in t.cells.iter().filter(|c| c.colspan == 1) {
        let x = &mut columns[c.col];
        *x = (x.0.min(c.bbox[0]), x.1.max(c.bbox[2]));
    }
    let over = |p: &Part| columns.iter().enumerate().any(|(k, c)| k > 0 && p.x1 > c.0 && p.x0 < c.1 && p.text.len() < 30);
    (r.parts.iter().filter(|p| over(p)).count() * 2 >= r.parts.len() && r.parts.iter().any(over) && r.parts.iter().all(|p| p.text.len() < 40)).then(|| [b[0], r.y - r.size, b[2], b[3]])
}

/// The cells of lines that cross.
fn grid(p: &Page, h: &[Rule], v: &[(f32, f32, f32)], hs: &[usize], vs: &[usize], all: &[Word], fuel: &Fuel) -> Option<Table> {
    let distinct = |mut a: Vec<f32>| {
        a.sort_by(f32::total_cmp);
        a.dedup_by(|b, a| *b - *a < 4.0);
        a
    };
    let mut xs: Vec<f32> = vs.iter().map(|&j| v[j].0).collect();
    let mut ys: Vec<f32> = hs.iter().map(|&i| h[i].y).collect();
    // Open at the sides: the lines across say where it ends.
    let left = hs.iter().map(|&i| h[i].x0).fold(f32::MAX, f32::min);
    let right = hs.iter().map(|&i| h[i].x1).fold(f32::MIN, f32::max);
    xs.extend([left, right]);
    ys.push(vs.iter().map(|&j| v[j].1).fold(f32::MAX, f32::min));
    ys.push(vs.iter().map(|&j| v[j].2).fold(f32::MIN, f32::max));
    let mut xs = distinct(xs);
    let ys = distinct(ys);
    // Ends of lines that stick out are not columns.
    if xs.len() > 3 && xs[1] - xs[0] < 8.0 {
        xs.remove(0);
    }
    if xs.len() > 3 && xs[xs.len() - 1] - xs[xs.len() - 2] < 8.0 {
        xs.pop();
    }
    let (nx, ny) = (xs.len().checked_sub(1)?, ys.len().checked_sub(1)?);
    if nx < 2 || ny < 1 || nx > 40 || ny > 600 {
        return None;
    }
    let b = [xs[0], ys[0], xs[nx], ys[ny]];
    // Curves and slanted strokes inside: a chart or a drawing.
    let curves = p.shapes.iter().filter(|s| s.kind == Kind::Path && s.bbox[0] >= b[0] && s.bbox[2] <= b[2] && s.bbox[1] >= b[1] && s.bbox[3] <= b[3]).count();
    if curves > 12 + nx * ny || !fuel.take(all.len() + p.shapes.len()) {
        return None;
    }
    let inner = inside(all, &b, fuel);
    // Every word is asked about the lines down the table.
    if !fuel.take(inner.len().saturating_mul(vs.len())) {
        return None;
    }
    let lines = rows(inner, fuel);
    if lines.is_empty() || !fuel.take(lines.len().saturating_mul(nx + vs.len())) {
        return None;
    }
    let column = |x: f32| xs[1..nx].iter().take_while(|&&s| s < x).count();
    let band = |y: f32| ys[1..ny].iter().take_while(|&&s| s < y).count();
    // Is there a line between columns `c` and `c + 1` at this height?
    let parted = |c: usize, y: f32| vs.iter().any(|&j| (v[j].0 - xs[c + 1]).abs() < 4.0 && v[j].1 <= y + 1.0 && v[j].2 >= y - 1.0);
    let mut cells: Vec<Cell> = Vec::new();
    let mut row = 0;
    let mut from = 0;
    while from < lines.len() {
        let k = band(lines[from].y - 0.3 * lines[from].size);
        let to = from + lines[from..].iter().take_while(|l| band(l.y - 0.3 * l.size) == k).count().max(1);
        let group = &lines[from..to];
        from = to;
        // Columns ruled but not rows: every line of print is a row, if most of
        // them have something in several columns.
        let several = group.iter().filter(|l| l.parts.iter().flat_map(|p| &p.words).map(|w| column((w.x0 + w.x1) / 2.0)).collect::<std::collections::BTreeSet<_>>().len() >= 2).count();
        let records = group.len() >= 3 && several * 10 >= group.len() * 8;
        for (n, l) in group.iter().enumerate() {
            if records && n > 0 {
                row += 1;
            }
            let y = l.y - 0.3 * l.size;
            for part in &l.parts {
                // Words go to their cell; cells with no line between are one.
                for w in &part.words {
                    let mut c = column((w.x0 + w.x1) / 2.0);
                    while c > 0 && !parted(c - 1, y) && cells.iter().any(|x| x.row == row && x.col + x.colspan == c) {
                        c -= 1;
                    }
                    let mut end = c;
                    while end + 1 < nx && w.x1 > xs[end + 1] + 2.0 && !parted(end, y) {
                        end += 1;
                    }
                    let bbox = [w.x0, w.y - 0.8 * w.size, w.x1, w.y + 0.2 * w.size];
                    match cells.iter_mut().rev().take_while(|x| x.row == row).find(|x| x.col <= c && x.col + x.colspan > c) {
                        Some(x) => {
                            if !x.text.is_empty() {
                                x.text.push(' ');
                            }
                            x.text.push_str(&w.text);
                            x.colspan = x.colspan.max(end + 1 - x.col);
                            x.bbox = [x.bbox[0].min(bbox[0]), x.bbox[1].min(bbox[1]), x.bbox[2].max(bbox[2]), x.bbox[3].max(bbox[3])];
                        }
                        None => cells.push(Cell { row, col: c, colspan: end + 1 - c, text: w.text.clone(), bbox }),
                    }
                }
            }
        }
        row += 1;
        if cells.len() > 20_000 {
            return None;
        }
    }
    cells.sort_by_key(|c| (c.row, c.col));
    let header = header_rows(&cells);
    Some(Table { label: String::new(), caption: String::new(), bbox: b, rows: row, cols: nx, header, cells })
}

/// One if the first row is of words and figures follow.
fn header_rows(cells: &[Cell]) -> usize {
    let first = cells.iter().filter(|c| c.row == 0);
    let words = first.clone().count() >= 2 && first.clone().all(|c| !numeric(&c.text) || c.text.len() == 4);
    let figures = cells.iter().filter(|c| c.row > 0).any(|c| numeric(&c.text));
    let cols = first.count();
    (words && (figures || cols >= 3)) as usize
}

/// Tables that only the places of their words show: rows of several parts
/// whose parts stand under each other. `list` is one column of a page, top to
/// bottom. Gives the lines each table takes.
pub(crate) fn aligned(list: &[Vec<Placed>]) -> Vec<(usize, usize, Table)> {
    let lines: Vec<Row> = list.iter().map(|w| row_of(w)).collect();
    let mut out = Vec::new();
    // A wide gap, or two gaps: more than a word space.
    let spread = |r: &Row| r.parts.len() >= 3 || r.parts.windows(2).any(|w| w[1].x0 - w[0].x1 > 1.2 * r.size);
    let mut fuel = 40 * lines.len() + 4000;
    let mut i = 0;
    while i < lines.len() {
        if !spread(&lines[i]) {
            i += 1;
            continue;
        }
        let (mut j, mut end, mut misses, mut many) = (i + 1, i + 1, 0, 1);
        while j < lines.len() {
            let gap = lines[j].y - lines[j - 1].y;
            if gap > 3.5 * lines[j].size || gap < 0.0 {
                break;
            }
            if spread(&lines[j]) {
                (end, misses, many) = (j + 1, 0, many + 1);
            } else {
                misses += 1;
                // A wrapped cell or a heading of a group, not running text.
                if misses > 3 || lines[j].parts.iter().any(|p| p.text.len() > 60) {
                    break;
                }
            }
            j += 1;
        }
        if many >= 3 && fuel > 0 {
            fuel = fuel.saturating_sub(8 * (end - i));
            // Perhaps without the first line, a heading above the table; not
            // with more cut off, or any list has an end that looks like one.
            let found = columned(&lines[i..end]).map(|t| (i, t)).or_else(|| columned(&lines[i + 1..end]).map(|t| (i + 1, t)));
            if let Some((from, t)) = found {
                out.push((from, end, t));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

fn columned(lines: &[Row]) -> Option<Table> {
    let b = [
        lines.iter().flat_map(|r| &r.parts).fold(f32::MAX, |m, p| m.min(p.x0)),
        lines.first()?.y - lines[0].size,
        lines.iter().flat_map(|r| &r.parts).fold(f32::MIN, |m, p| m.max(p.x1)),
        lines.last()?.y + 0.3 * lines[lines.len() - 1].size,
    ];
    // No page is wider; `columns` looks at every half point.
    if !(b[2] - b[0] < 5000.0) {
        return None;
    }
    let cuts = columns(lines, &b, &[], false)?;
    let cols = cuts.len() + 1;
    if cols > 30 {
        return None;
    }
    let col = |x: f32| cuts.iter().take_while(|&&s| s < x).count();
    let mut cells: Vec<Cell> = Vec::new();
    let mut row = 0;
    let mut crossing = 0;
    for (k, r) in lines.iter().enumerate() {
        let parts: Vec<Part> = r.parts.iter().cloned().flat_map(|p| split_at(p, &cuts)).collect();
        // A line in a later column only goes on with a cell above.
        let more = k > 0
            && parts.iter().all(|p| col(p.x0 + 1.0) > 0 && !numeric(&p.text) && p.text.starts_with(|c: char| c.is_lowercase() || c == '('))
            && r.y - lines[k - 1].y < 1.6 * r.size;
        if k > 0 && !more {
            row += 1;
        }
        for p in parts {
            let (from, to) = (col(p.x0 + 1.0), col(p.x1 - 1.0).max(col(p.x0 + 1.0)));
            crossing += (to > from) as usize;
            let bbox = [p.x0, r.y - 0.8 * r.size, p.x1, r.y + 0.2 * r.size];
            match cells.iter_mut().rev().take_while(|c| c.row == row).find(|c| c.col <= to && c.col + c.colspan > from) {
                Some(c) => {
                    c.text.push(' ');
                    c.text.push_str(&p.text);
                    c.colspan = c.colspan.max(to + 1 - c.col);
                    c.bbox = [c.bbox[0].min(bbox[0]), c.bbox[1].min(bbox[1]), c.bbox[2].max(bbox[2]), c.bbox[3].max(bbox[3])];
                }
                None => cells.push(Cell { row, col: from, colspan: to + 1 - from, text: p.text, bbox }),
            }
        }
    }
    // Running text set wide crosses the strips all the time.
    if crossing * 8 > cells.len() {
        return None;
    }
    one_each(&mut cells);
    let header = header_rows(&cells);
    let t = Table { label: String::new(), caption: String::new(), bbox: b, rows: row + 1, cols, header, cells };
    plausible(&t, false).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn labels() {
        for (t, want) in [("Table 1. Results", Some("Table 1")), ("TABLE IV Costs", Some("Table IV")), ("Table S2: x", Some("Table S2")), ("Table 2.1 y", Some("Table 2.1")),
            ("Table 3Results of", Some("Table 3")), ("Tables 1 and 2", None), ("Table of contents", None), ("Tableau 2", None), ("Table", None), ("Table 1234 x", None)] {
            assert_eq!(label(t).as_deref(), want, "{t}");
        }
    }
}
