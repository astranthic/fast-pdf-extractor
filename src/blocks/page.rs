//! One page: words, lines of print, columns and the order they are read in.

use crate::layout::{Char, FontInfo, Gap, Layout, Page, Shape};
use crate::table::Table;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const MONO: u8 = 4;

/// No page of print has more lines; a file that does loses the rest.
const LINES: usize = 8_000;
/// Words on a page beyond any real one, and columns beyond any layout.
const WORDS: usize = 200_000;
const GUTTERS: usize = 48;

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    pub style: u8,
    /// Its font, an index into `Layout::fonts`.
    pub face: u16,
    /// Index into `Sheet::links`, from 1; 0 is none.
    pub link: u32,
    /// The characters of the page it was made of.
    from: u32,
    to: u32,
    /// A blank stands before it.
    pub spaced: bool,
    mcid: i32,
}

/// Words on one baseline in one column.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    /// What holds for most of its characters.
    pub style: u8,
    /// The font of its longest word.
    pub face: u16,
    pub words: Vec<Word>,
    pub text: String,
    /// Where each word starts in `text`.
    pub starts: Vec<u32>,
    pub region: u32,
    pub rtl: bool,
    /// Role in the structure tree of a tagged file.
    pub role: u8,
    /// Not a line but a table, from 1 in `Sheet::tables`.
    pub table: u32,
}

/// Roles that matter here.
pub const H1: u8 = 1; // .. H6 = 6
pub const HEADING: u8 = 7;
pub const TITLE: u8 = 8;
pub const CAPTION: u8 = 9;
pub const NOTE: u8 = 10;

fn role(name: &str) -> u8 {
    match name {
        "H1" => H1,
        "H2" => 2,
        "H3" => 3,
        "H4" => 4,
        "H5" => 5,
        "H6" => 6,
        "H" => HEADING,
        "Title" => TITLE,
        "Caption" => CAPTION,
        "Note" | "FENote" => NOTE,
        _ => 0,
    }
}

/// A part of the page read from top to bottom: where its text starts and ends.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x0: f32,
    pub x1: f32,
}

#[derive(Default)]
pub struct Sheet {
    pub width: f32,
    pub height: f32,
    /// In reading order.
    pub lines: Vec<Line>,
    pub regions: Vec<Region>,
    pub links: Vec<String>,
    /// Short rules near the bottom left of a column: footnotes follow.
    pub feet: Vec<[f32; 3]>,
    pub tables: Vec<Table>,
    /// The angle the page was read turned by, and its size before.
    pub turn: Option<(i16, f32, f32)>,
}

/// Is this word a part of the table in that box?
fn within(w: &Word, b: &[f32; 4]) -> bool {
    let x = (w.x0 + w.x1) / 2.0;
    w.y > b[1] && w.y <= b[3] + 0.2 * w.size && x > b[0] - 2.0 && x < b[2] + 2.0
}

fn style_of(f: &FontInfo) -> u8 {
    let low = |w: &[&str]| w.iter().any(|w| f.name.as_bytes().windows(w.len()).any(|x| x.eq_ignore_ascii_case(w.as_bytes())));
    let mono = low(&["mono", "courier", "consol", "typewriter", "cmtt", "menlo", "inconsolata", "sourcecode", "lucidatype", "sftt", "lmtt"]);
    // TeX and the free Times clones say it in their own way.
    let bold = f.bold || low(&["-medi", "cmbx", "cmssbx", "sfbx", "cmb10"]) || f.name.ends_with("-B");
    let italic = f.italic || low(&["ital", "cmti", "sfti"]);
    (bold as u8 * BOLD) | (italic as u8 * ITALIC) | (mono || f.fixed && !f.serif && low(&["code", "tt"])) as u8 * MONO
}

pub fn styles(l: &Layout) -> Vec<u8> {
    l.fonts.iter().map(style_of).collect()
}

/// Characters drawn one after the other without a gap.
fn words(chars: &[Char], styles: &[u8]) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::with_capacity(chars.len() / 5 + 1);
    let mut last_y = f32::NAN;
    let mut blank = false;
    let mut open = false;
    for (k, c) in chars.iter().enumerate() {
        if c.hidden || c.angle.abs() > 10 || c.ch == '\0' || c.ch.is_control() {
            open = false;
            continue;
        }
        if c.ch.is_whitespace() {
            (blank, open) = (true, false);
            continue;
        }
        let style = styles.get(c.font as usize).copied().unwrap_or(0) | if c.fake_bold { BOLD } else { 0 };
        match out.last_mut() {
            // Scripts belong to the word they are attached to.
            Some(w) if open && c.gap == Gap::None && c.x0 > w.x0 - 0.5 * c.size && c.x0 < w.x1 + 0.5 * c.size.max(w.size) && c.x0 > w.x1 - 1.5 * c.size && (c.y - last_y).abs() < 0.6 * c.size.max(w.size) => {
                w.text.push(c.ch);
                w.x1 = w.x1.max(c.x1);
                w.to = k as u32 + 1;
                if c.size > w.size {
                    (w.size, w.y, w.style, w.face) = (c.size, c.y, style, c.font);
                }
            }
            _ => out.push(Word {
                text: c.ch.to_string(),
                x0: c.x0.min(c.x1),
                x1: c.x1.max(c.x0),
                y: c.y,
                size: c.size,
                style,
                face: c.font,
                link: 0,
                from: k as u32,
                to: k as u32 + 1,
                spaced: blank || c.gap == Gap::Space,
                mcid: c.mcid,
            }),
        }
        (last_y, blank, open) = (c.y, false, true);
    }
    out.retain(|w| w.x0.is_finite() && w.x1.is_finite() && w.y.is_finite() && w.size.is_finite() && w.size > 0.0);
    out
}

/// Words on one baseline (give or take a script), top to bottom, left to right.
fn rows(mut w: Vec<Word>) -> Vec<Vec<Word>> {
    w.sort_by(|a, b| b.size.total_cmp(&a.size).then(a.y.total_cmp(&b.y)));
    // (baseline, size, words), kept sorted by baseline.
    let mut lines: Vec<(f32, f32, Vec<Word>)> = Vec::new();
    for w in w {
        let at = lines.partition_point(|l| l.0 < w.y);
        let mut best: Option<(f32, usize)> = None;
        for k in at.saturating_sub(3)..(at + 3).min(lines.len()) {
            let l = &lines[k];
            let d = (w.y - l.0).abs();
            let small = w.size < 0.85 * l.1;
            // A script stands beside what it belongs to; small print that
            // only lies near a large letter is a line of its own.
            let near = if small { d < 0.55 * l.1 && (d < 0.2 * w.size || w.text.len() <= 3 && l.2.iter().take(200).any(|o| w.x0 < o.x1 + 0.3 * l.1 && w.x1 > o.x0 - 0.3 * l.1)) } else { d < 0.3 * w.size.min(l.1) };
            if near && best.map_or(true, |b| d < b.0) {
                best = Some((d, k));
            }
        }
        match best {
            Some((_, k)) => lines[k].2.push(w),
            None if lines.len() < LINES => lines.insert(at, (w.y, w.size, vec![w])),
            None => {}
        }
    }
    lines
        .into_iter()
        .map(|(_, _, mut w)| {
            w.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            leaders(&mut w);
            w
        })
        .collect()
}

/// ". . . . . ." becomes one word.
fn leaders(w: &mut Vec<Word>) {
    let dot = |w: &Word| !w.text.is_empty() && w.text.chars().all(|c| matches!(c, '.' | '·' | '…'));
    if !w.iter().any(dot) {
        return;
    }
    let mut out: Vec<Word> = Vec::with_capacity(w.len());
    let mut many = 0;
    for x in w.drain(..) {
        match out.last_mut() {
            Some(l) if dot(&x) && dot(l) && x.x0 - l.x1 < 3.0 * x.size => {
                l.x1 = x.x1;
                l.to = l.to.max(x.to);
                many += 1;
                if many == 2 {
                    l.text = "....".into();
                } else if many < 2 {
                    l.text.push_str(&x.text);
                }
            }
            _ => {
                many = 0;
                out.push(x);
            }
        }
    }
    *w = out;
}

/// A strip of white between two columns of text.
#[derive(Clone, Copy, Debug)]
pub struct Gutter {
    x0: f32,
    x1: f32,
    top: f32,
    bottom: f32,
    /// Rows with text on the left and on the right.
    left: u32,
    right: u32,
    /// Those of them where that text is a long piece of a line.
    long_left: u32,
    long_right: u32,
    /// Lines that start with a bullet: a list is a column, short as it may be.
    listed: u32,
    /// Rows where both sides stand on one baseline.
    level: u32,
    /// One side is a sidebar: narrow, with a run of lines of its own.
    aside: bool,
    group: u32,
}

impl Gutter {
    fn mid(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }

    fn count(&mut self, row: &[Word], size: f32) {
        let mid = self.mid();
        let k = row.partition_point(|w| w.x0 < mid);
        // The piece of line beside the strip: what is beyond a wide gap (the
        // number in front of an entry, say) is not what makes a column.
        let apart = |w: &[Word]| w[1].x0 - w[0].x1 > 2.2 * size;
        let from = row[..k].windows(2).rposition(apart).map_or(0, |i| i + 1);
        let to = row[k..].windows(2).position(apart).map_or(row.len(), |i| k + i + 1);
        if let (Some(a), Some(b)) = (row[from..k].first(), row[k..to].first()) {
            self.level += ((a.y - b.y).abs() < 0.12 * size) as u32;
        }
        for (side, part) in [(false, &row[from..k]), (true, &row[k..to])] {
            let (Some(a), Some(b)) = (part.first(), part.last()) else { continue };
            let chars: usize = part.iter().take(8).map(|w| w.text.len()).sum();
            self.listed += (part.len() > 1 && matches!(a.text.as_str(), "•" | "▪" | "‣" | "●" | "◦" | "■")) as u32;
            let long = b.x1 - a.x0 > 9.0 * size && (part.len() >= 4 || chars >= 30);
            if side {
                self.right += 1;
                self.long_right += long as u32;
            } else {
                self.left += 1;
                self.long_left += long as u32;
            }
        }
    }
}

/// The part of [a, b] that no word of the row covers, if it is wide enough.
fn free(row: &[Word], a: f32, b: f32, least: f32) -> Option<(f32, f32)> {
    let (mut a, mut b) = (a, b);
    // Words are sorted by their left edge; few overlap.
    let k = row.partition_point(|w| w.x0 < a);
    for w in &row[k.saturating_sub(3)..] {
        if w.x0 >= b {
            break;
        }
        if w.x1 <= a {
            continue;
        }
        // Keep the wider side.
        if w.x0 - a >= b - w.x1 {
            b = w.x0;
        } else {
            a = w.x1;
        }
        if b - a < least {
            return None;
        }
    }
    (b - a >= least).then_some((a, b))
}

fn gutters(rows: &[Vec<Word>], size: f32) -> Vec<Gutter> {
    let least = 0.65 * size;
    let left = rows.iter().filter_map(|r| r.first()).map(|w| w.x0).fold(f32::MAX, f32::min);
    let right = rows.iter().filter_map(|r| r.last()).map(|w| w.x1).fold(f32::MIN, f32::max);
    let width = right - left;
    if !(width > 20.0 * size) || rows.len() < 4 {
        return Vec::new();
    }
    let (from, to) = (left + 0.12 * width, right - 0.12 * width);
    let mut open: Vec<Gutter> = Vec::new();
    let mut done: Vec<Gutter> = Vec::new();
    // Each row is compared with each open strip, and strips look back once.
    let mut back = 40 * rows.len() + 8 * rows.iter().map(Vec::len).sum::<usize>() + 4000;
    for (i, row) in rows.iter().enumerate() {
        let y = row.first().map_or(0.0, |w| w.y);
        open.retain_mut(|g| match free(row, g.x0, g.x1, least) {
            Some((a, b)) => {
                (g.x0, g.x1, g.bottom) = (a, b, y);
                g.count(row, size);
                true
            }
            None => {
                done.push(*g);
                false
            }
        });
        let mut end = f32::MIN;
        for w in row {
            let (a, b) = (end.max(from), w.x0.min(to));
            if end > f32::MIN && b - a >= least && open.len() < 24 && !open.iter().any(|g| g.x0.max(a) + least <= g.x1.min(b)) {
                let mut g = Gutter { x0: a, x1: b, top: y, bottom: y, left: 0, right: 0, long_left: 0, long_right: 0, listed: 0, level: 0, aside: false, group: 0 };
                g.count(row, size);
                // Columns may start higher on one side.
                for up in rows[..i].iter().rev() {
                    if back == 0 {
                        break;
                    }
                    back = back.saturating_sub(1 + up.len() / 4);
                    let Some((a, b)) = free(up, g.x0, g.x1, least) else { break };
                    (g.x0, g.x1, g.top) = (a, b, up.first().map_or(g.top, |w| w.y));
                    g.count(up, size);
                }
                open.push(g);
            }
            end = end.max(w.x1);
        }
    }
    done.append(&mut open);
    // Strips at one place, cut apart by a heading or a figure, count together.
    done.retain(|g| g.left + g.right > 0);
    done.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    done.truncate(2000);
    let mut sums: Vec<[u32; 6]> = Vec::new();
    let mut end = f32::MIN;
    let mut start = f32::MIN;
    for g in &mut done {
        if g.mid() > end || g.mid() - start > 3.0 * size {
            sums.push([0; 6]);
            (start, end) = (g.mid(), g.x1);
        }
        g.group = sums.len() as u32 - 1;
        let s = &mut sums[g.group as usize];
        // Strips that look at the same rows again say nothing new.
        *s = [s[0].max(g.left), s[1].max(g.right), s[2].max(g.long_left), s[3].max(g.long_right), s[4].max(g.listed), s[5].max(g.level)];
        end = end.max(g.x1);
    }
    done.retain_mut(|g| {
        let [l, r, ll, lr, listed, level] = sums[g.group as usize];
        let (left, right) = (ll >= 3 && 2 * ll >= l, lr >= 3 && 2 * lr >= r);
        // Prose on both sides, or prose beside a bulleted list.
        if l >= 3 && r >= 3 && (left && right || (left || right) && listed >= 5) {
            return true;
        }
        // Or beside a sidebar, whose lines keep their own baselines: labels of
        // a table or a list stand level with what they name.
        g.aside = l >= 5 && r >= 5 && (left || right) && 5 * level <= l.min(r) && g.x1 - g.x0 >= 1.1 * size && sidebar(rows, g, right, size);
        g.aside
    });
    // Two gutters are a column apart at least: of two closer ones the lesser is
    // the space behind list numbers or between the cells of a table.
    let weight = |g: &Gutter| sums[g.group as usize][2] + sums[g.group as usize][3];
    done.sort_by(|a, b| weight(b).cmp(&weight(a)).then((a.group).cmp(&b.group)));
    let mut kept: Vec<Gutter> = Vec::with_capacity(done.len());
    for g in done {
        if !kept.iter().any(|k| k.group != g.group && (k.mid() - g.mid()).abs() < 9.0 * size) {
            kept.push(g);
        }
        if kept.len() == GUTTERS {
            break;
        }
    }
    kept
}

/// Is the side of the strip away from the prose a narrow column of words? If
/// so, the strip starts and ends where that column and the prose do: a short
/// line further up or down (a heading, the end of a title) is no part of them.
fn sidebar(rows: &[Vec<Word>], g: &mut Gutter, on_left: bool, size: f32) -> bool {
    let mid = g.mid();
    let (mut narrow, mut wide, mut words, mut letters) = (0.0f32, 0.0f32, 0, 0);
    let (mut end, mut last) = (f32::MIN, f32::MIN);
    // Rows of the other side, and those of them that reach to the strip.
    let (mut rows_there, mut at_strip) = (0, 0);
    // The run of lines that leads up to the prose.
    let (mut first, mut above, mut before, mut both) = (f32::MIN, f32::MIN, size, false);
    for row in rows {
        let Some(y) = row.first().map(|w| w.y).filter(|&y| y >= g.top - 0.1 && y <= g.bottom + 0.1) else { continue };
        let k = row.partition_point(|w| w.x0 < mid);
        let (side, other) = if on_left { (&row[..k], &row[k..]) } else { (&row[k..], &row[..k]) };
        if !both {
            let tall = row.first().map_or(size, |w| w.size.max(size));
            if y - above > 2.2 * tall.max(before) {
                first = y;
            }
            (above, before) = (y, tall);
            both = !side.is_empty() && !other.is_empty();
        }
        if let (Some(a), Some(b)) = (side.first(), side.last()) {
            narrow = narrow.max(b.x1 - a.x0);
            for w in side {
                words += 1;
                letters += w.text.chars().any(char::is_alphabetic) as u32;
            }
            // It goes on below the prose only line by line.
            if !other.is_empty() || y - last < 2.2 * size {
                last = y;
            }
        }
        if let (Some(a), Some(b)) = (other.first(), other.last()) {
            wide = wide.max(b.x1 - a.x0);
            end = end.max(y);
            rows_there += 1;
            at_strip += (if on_left { a.x0 <= g.x1 + 3.0 * size } else { b.x1 >= g.x0 - 4.0 * size }) as u32;
        }
    }
    (g.top, g.bottom) = (first.max(g.top), end.max(last));
    // The prose begins at this strip, not somewhere beyond it.
    narrow < 0.5 * wide && words >= 8 && 2 * letters > words && 5 * at_strip >= 3 * rows_there
}

/// Two columns of tables: lines across that all end before a strip, others
/// that all start behind it, and none that crosses it.
fn ruled_gutters(shapes: &[Shape], width: f32, out: &mut Vec<Gutter>) {
    let rules: Vec<[f32; 4]> = shapes.iter().filter(|s| s.bbox[3] - s.bbox[1] < 2.0 && s.bbox[2] - s.bbox[0] > 0.2 * width && s.bbox[2] - s.bbox[0] < 0.55 * width).map(|s| s.bbox).take(2000).collect();
    let middle = |r: &&[f32; 4]| (r[0] + r[2]) / 2.0 < width / 2.0;
    let left: Vec<&[f32; 4]> = rules.iter().filter(middle).collect();
    let right: Vec<&[f32; 4]> = rules.iter().filter(|r| !middle(r)).collect();
    if left.len() < 5 || right.len() < 5 {
        return;
    }
    let x0 = left.iter().fold(f32::MIN, |m, r| m.max(r[2]));
    let x1 = right.iter().fold(f32::MAX, |m, r| m.min(r[0]));
    if x1 - x0 < 4.0 {
        return;
    }
    let top = rules.iter().fold(f32::MAX, |m, r| m.min(r[1]));
    let bottom = rules.iter().fold(f32::MIN, |m, r| m.max(r[1]));
    out.push(Gutter { x0, x1, top: top - 24.0, bottom: bottom + 12.0, left: 9, right: 9, long_left: 9, long_right: 9, listed: 0, level: 0, aside: false, group: 0 });
}

fn make_line(mut words: Vec<Word>, chars: &[Char]) -> Line {
    let big = words.iter().fold(None::<&Word>, |m, w| match m {
        Some(m) if m.size * m.text.len() as f32 >= w.size * w.text.len() as f32 => Some(m),
        _ => Some(w),
    });
    let (y, size) = big.map_or((0.0, 10.0), |w| (w.y, w.size));
    let face = words.iter().max_by_key(|w| w.text.len()).map_or(0, |w| w.face);
    let x0 = words.iter().fold(f32::MAX, |m, w| m.min(w.x0));
    let x1 = words.iter().fold(f32::MIN, |m, w| m.max(w.x1));
    let (mut all, mut counts) = (0, [0usize; 3]);
    for w in &words {
        let n = w.text.len();
        all += n;
        for (k, c) in counts.iter_mut().enumerate() {
            *c += if w.style >> k & 1 == 1 { n } else { 0 };
        }
    }
    // Signs in a bold heading are often not bold.
    let style = (0..3).filter(|&k| counts[k] * 10 >= all * if k == 0 { 7 } else { 8 }).fold(0, |s, k| s | 1 << k);
    let rtl = words.iter().any(|w| w.text.chars().any(crate::interp::is_right));
    let mut line = Line { x0, x1, y, size, style, face, rtl, ..Line::default() };
    if rtl {
        // Letters are in the order of drawing: put them where they are read.
        let mut order: Vec<usize> = (0..words.len()).collect();
        order.sort_by_key(|&k| words[k].from);
        let mine: Vec<Char> = order.iter().flat_map(|&k| &chars[words[k].from as usize..words[k].to as usize]).filter(|c| !c.hidden && c.angle.abs() <= 10).copied().collect();
        if let Some(t) = crate::interp::rtl::compose(&mine) {
            line.text = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let w = Word { text: line.text.clone(), x0, x1, ..words.swap_remove(0) };
            line.starts = vec![0];
            line.words = vec![w];
            return line;
        }
    }
    let mut end = f32::MIN;
    for w in &words {
        if !line.text.is_empty() && (w.spaced && w.x0 - end > 0.02 * w.size || w.x0 - end > 0.15 * w.size) {
            line.text.push(' ');
        }
        line.starts.push(line.text.len() as u32);
        line.text.push_str(&w.text);
        end = w.x1;
    }
    line.words = words;
    line
}

/// Lines in reading order: left column before right one, with what goes across
/// both in its place.
fn order(mut lines: Vec<Line>, gutters: &[Gutter], right_first: bool, depth: usize, out: &mut Vec<Line>, regions: &mut Vec<Region>) {
    let best = if depth < 12 && lines.len() > 1 {
        gutters
            .iter()
            .filter(|g| {
                let mid = g.mid();
                let near = |l: &&Line| l.y >= g.top - 0.5 * l.size && l.y <= g.bottom + 0.5 * l.size;
                lines.iter().filter(near).any(|l| l.x1 <= mid) && lines.iter().filter(near).any(|l| l.x0 >= mid)
            })
            .max_by_key(|g| g.long_left + g.long_right)
    } else {
        None
    };
    let Some(g) = best else {
        lines.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
        if lines.is_empty() {
            return;
        }
        let mut a: Vec<f32> = lines.iter().map(|l| l.x0).collect();
        let mut b: Vec<f32> = lines.iter().map(|l| l.x1).collect();
        a.sort_by(f32::total_cmp);
        b.sort_by(f32::total_cmp);
        // Where most lines start, if many do: headings may stand further out.
        let (mut left, mut most, mut from) = (a[a.len() / 20], 0, 0);
        for k in 0..a.len() {
            while a[k] - a[from] > 1.0 {
                from += 1;
            }
            if k - from + 1 > most {
                (most, left) = (k - from + 1, if (k - from + 1) * 10 >= a.len() * 4 { a[from] } else { left });
            }
        }
        let region = Region { x0: left, x1: b[b.len() - 1 - b.len() / 20] };
        let id = regions.len() as u32;
        regions.push(region);
        out.extend(lines.into_iter().map(|l| Line { region: id, ..l }));
        return;
    };
    let mid = g.mid();
    let across = |l: &Line| l.x0 < mid && l.x1 > mid;
    // From the last line across above the strip to the first one below it.
    let above = lines.iter().filter(|l| across(l) && l.y < g.top + 0.3 * l.size || g.aside && l.y < g.top - 0.5 * l.size).fold(f32::MIN, |m, l| m.max(l.y));
    let below = lines.iter().filter(|l| across(l) && l.y > g.bottom - 0.3 * l.size && l.y > above || g.aside && l.y > g.bottom + 0.5 * l.size).fold(f32::MAX, |m, l| m.min(l.y));
    let n = lines.len();
    let mut parts: [Vec<Line>; 4] = Default::default();
    for l in lines {
        let k = if l.y <= above {
            0
        } else if l.y >= below || across(&l) {
            3
        } else if (l.x0 >= mid) != right_first {
            2
        } else {
            1
        };
        parts[k].push(l);
    }
    if parts.iter().any(|p| p.len() == n) {
        // Nothing was told apart: no further with this strip.
        let rest: Vec<Gutter> = gutters.iter().filter(|x| !std::ptr::eq(*x, g)).copied().collect();
        let all = parts.into_iter().flatten().collect();
        return order(all, &rest, right_first, depth + 1, out, regions);
    }
    for p in parts {
        order(p, gutters, right_first, depth + 1, out, regions);
    }
}

fn placed(w: &Word) -> crate::table::Placed<'_> {
    (&w.text, w.x0, w.x1, w.y, w.size, w.spaced)
}

/// What stands for a table among the lines.
fn piece(t: &Table, number: usize) -> Line {
    let [x0, y0, x1, _] = t.bbox;
    Line { x0, x1, y: y0 + 1.0, size: 1.0, table: number as u32, ..Line::default() }
}

/// Finds tables that only the places of the words show, column by column.
fn aligned(sheet: &mut Sheet, p: &Page) {
    let mut out: Vec<Line> = Vec::with_capacity(sheet.lines.len());
    let mut lines = std::mem::take(&mut sheet.lines).into_iter().peekable();
    while let Some(first) = lines.next() {
        let plain = |l: &Line| l.table == 0 && !l.rtl && l.style & MONO == 0;
        if !plain(&first) {
            out.push(first);
            continue;
        }
        let region = first.region;
        let mut run = vec![first];
        while let Some(l) = lines.next_if(|l| l.region == region && plain(l)) {
            run.push(l);
        }
        let list: Vec<Vec<crate::table::Placed>> = run.iter().map(|l| l.words.iter().map(placed).collect()).collect();
        let found = crate::table::aligned(&list);
        drop(list);
        let mut run = run.into_iter().enumerate();
        for (from, to, t) in found.into_iter().filter(|x| !crate::table::pictured(p, &x.2.bbox, x.2.rows * x.2.cols)) {
            out.extend(run.by_ref().take_while(|x| x.0 < from).map(|x| x.1));
            // `take_while` has taken the first line of the table already.
            run.by_ref().take(to - from - 1).for_each(drop);
            out.push(Line { region, ..piece(&t, sheet.tables.len() + 1) });
            sheet.tables.push(t);
        }
        out.extend(run.map(|x| x.1));
    }
    sheet.lines = out;
}

/// A large first letter goes to the word it begins: the highest one beside it.
fn drop_caps(w: &mut Vec<Word>, size: f32) {
    let big = |w: &Word| w.size > 1.7 * size && w.text.chars().count() == 1 && w.text.chars().all(char::is_uppercase);
    let caps: Vec<usize> = (0..w.len()).filter(|&k| big(&w[k])).take(16).collect();
    let mut gone = Vec::new();
    for k in caps {
        let c = w[k].clone();
        let beside = (0..w.len())
            .filter(|&j| {
                let o = &w[j];
                o.size < 1.3 * size && o.x0 >= c.x1 - 0.3 * size && o.x0 < c.x1 + 1.5 * size && o.y > c.y - c.size && o.y <= c.y + 0.3 * size && o.text.starts_with(char::is_alphabetic)
            })
            .min_by(|&a, &b| w[a].y.total_cmp(&w[b].y).then(w[a].x0.total_cmp(&w[b].x0)));
        // It is the letter of that line only if the line starts where it ends,
        // and lines stand beside it: not a large letter of a figure.
        if let Some(j) = beside.filter(|&j| w[j].y < c.y - 0.5 * size) {
            let o = &mut w[j];
            // "O" and "n": one word; "A" and "long": two.
            if o.text.starts_with(char::is_lowercase) && o.x0 - c.x1 < 0.45 * size || c.text != "A" && c.text != "I" {
                o.text.insert_str(0, &c.text);
            } else {
                o.text.insert_str(0, &format!("{} ", c.text));
            }
            o.x0 = c.x0;
            gone.push(k);
        }
    }
    if !gone.is_empty() {
        let mut k = 0;
        w.retain(|_| {
            k += 1;
            !gone.contains(&(k - 1))
        });
    }
}

/// The size most characters of the page have.
fn usual_size(w: &[Word]) -> f32 {
    let mut v: Vec<(f32, usize)> = w.iter().map(|w| (w.size, w.text.len())).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = v.iter().map(|x| x.1).sum::<usize>() / 2;
    let mut n = 0;
    for (s, k) in v {
        n += k;
        if n >= half {
            return s;
        }
    }
    10.0
}

/// `under`: the captions of this document stand below their tables.
pub fn sheet(p: &Page, styles: &[u8], roles: &std::collections::HashMap<(usize, i32), String>, number: usize, under: bool) -> Sheet {
    // A page whose text runs upwards or downwards is read turned.
    let turned = crate::table::turned(p);
    let turn = turned.as_ref().map(|t| (t.1, p.width, p.height));
    let p = turned.as_ref().map_or(p, |t| &t.0);
    let mut sheet = Sheet { width: p.width, height: p.height, turn, ..Sheet::default() };
    // A scan with its text layer: all that there is to read is invisible.
    let on = |c: &Char| c.x0 >= -1.0 && c.x0 <= p.width && c.y >= 0.0 && c.y <= p.height + c.size && c.size >= 1.6;
    let scanned = p.pictures.iter().any(|x| (x.bbox[2] - x.bbox[0]) * (x.bbox[3] - x.bbox[1]) > 0.5 * p.width * p.height)
        && p.chars.iter().filter(|c| !c.hidden).count() * 10 < p.chars.iter().filter(|c| c.hidden && on(c)).count();
    let shown: Vec<Char>;
    let chars = if scanned {
        shown = p.chars.iter().map(|c| Char { hidden: !on(c), ..*c }).collect();
        &shown
    } else {
        &p.chars
    };
    let mut w = words(chars, styles);
    w.truncate(WORDS);
    let mut pieces = Vec::new();
    let take = |t: Table, w: &mut Vec<Word>, sheet: &mut Sheet, pieces: &mut Vec<Line>| {
        let before = w.len();
        w.retain(|w| !within(w, &t.bbox));
        if w.len() < before && t.rows > 0 {
            pieces.push(piece(&t, sheet.tables.len() + 1));
            sheet.tables.push(t);
        }
    };
    for t in crate::table::tables(p, under).into_iter().take(200) {
        take(t, &mut w, &mut sheet, &mut pieces);
    }
    if !p.shapes.is_empty() {
        let taken: Vec<[f32; 4]> = sheet.tables.iter().map(|t| t.bbox).collect();
        let placed: Vec<crate::table::Placed> = w.iter().map(placed).collect();
        for t in crate::table::drawn(p, &placed, &taken) {
            take(t, &mut w, &mut sheet, &mut pieces);
        }
    }
    for l in p.links.iter().take(2000) {
        let Some(uri) = l.uri.as_ref().filter(|u| !u.is_empty() && u.len() < 2000) else { continue };
        sheet.links.push(uri.clone());
        let n = sheet.links.len() as u32;
        let [x0, y0, x1, y1] = l.bbox;
        for w in &mut w {
            let (x, y) = ((w.x0 + w.x1) / 2.0, w.y - 0.3 * w.size);
            if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
                w.link = n;
            }
        }
    }
    let size = usual_size(&w);
    drop_caps(&mut w, size);
    let rows = rows(w);
    let mut gutters = gutters(&rows, size);
    ruled_gutters(&p.shapes, p.width, &mut gutters);
    let mut lines = Vec::with_capacity(rows.len() * 2);
    for row in rows {
        let y = row.first().map_or(0.0, |w| w.y);
        let mut cuts: Vec<f32> = gutters.iter().filter(|g| y >= g.top - 0.5 * size && y <= g.bottom + 0.5 * size).map(Gutter::mid).collect();
        cuts.sort_by(f32::total_cmp);
        let mut part: Vec<Word> = Vec::new();
        for w in row {
            if part.last().is_some_and(|l| cuts.iter().any(|&c| l.x1 <= c && c <= w.x0)) {
                lines.push(make_line(std::mem::take(&mut part), chars));
            }
            part.push(w);
        }
        if !part.is_empty() {
            lines.push(make_line(part, chars));
        }
    }
    lines.extend(pieces);
    if !roles.is_empty() {
        for l in &mut lines {
            l.role = l.words.first().and_then(|w| roles.get(&(number, w.mcid))).map_or(0, |r| role(r));
        }
    }
    let right = lines.iter().filter(|l| l.rtl).count() * 2 > lines.len();
    order(lines, &gutters, right, 0, &mut sheet.lines, &mut sheet.regions);
    aligned(&mut sheet, p);
    for s in &p.shapes {
        let [x0, y0, x1, y1] = s.bbox;
        if y1 - y0 < 2.0 && x1 - x0 > 30.0 && x1 - x0 < 0.4 * p.width && y0 > 0.5 * p.height && sheet.feet.len() < 16 {
            sheet.feet.push([x0, x1, y0]);
        }
    }
    sheet
}
