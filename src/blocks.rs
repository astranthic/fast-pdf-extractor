//! What stands on the pages, as blocks in reading order: headings, paragraphs, lists, tables.

use crate::layout::{Char, Gap, Layout};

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
}

/// Lines read from the picture of a page (OCR) take the place of its characters.
/// One line of print per row, tab separated: page from 0, x0, y0, x1, y1, text.
pub fn add_lines(l: &mut Layout, lines: &str) {
    let mut cleared = std::collections::HashSet::new();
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

/// A stand-in: every line of print is a paragraph.
pub fn blocks(l: &Layout) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for (page, p) in l.pages.iter().enumerate() {
        let mut fresh = true;
        for c in p.chars.iter().filter(|c| !c.hidden) {
            let top = [c.x0, c.y - c.size, c.x1, c.y];
            if c.gap == Gap::Jump || fresh {
                fresh = false;
                out.push(Block {
                    kind: Kind::Paragraph,
                    level: 0,
                    page,
                    bbox: top,
                    text: String::new(),
                    marker: String::new(),
                    sentences: Vec::new(),
                    rows: Vec::new(),
                    header: 0,
                });
            }
            let b = out.last_mut().unwrap();
            if c.gap == Gap::Space {
                b.text.push(' ');
            }
            b.text.push(c.ch);
            b.bbox = [b.bbox[0].min(top[0]), b.bbox[1].min(top[1]), b.bbox[2].max(top[2]), b.bbox[3].max(top[3])];
        }
    }
    for b in &mut out {
        b.sentences = vec![Sentence { text: b.text.clone(), bbox: b.bbox }];
    }
    out
}

fn quote(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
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
