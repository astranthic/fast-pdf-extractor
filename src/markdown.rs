//! Blocks as Markdown (GitHub's kind): headings, lists, tables, code, links.

use crate::blocks::{Block, Kind, Mark};

/// Text that Markdown must show as it is. `start`: it begins a line.
fn escape(o: &mut String, s: &str, start: bool) {
    let mut chars = s.char_indices().peekable();
    if start {
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        let after = |k: usize| s[k..].chars().next().is_none_or(char::is_whitespace);
        if digits > 0 && digits < 10 && s[digits..].starts_with(['.', ')']) && after(digits + 1) {
            // "1999. A year" is not a list.
            o.push_str(&s[..digits]);
            o.push('\\');
            o.push_str(&s[digits..digits + 1]);
            while chars.peek().is_some_and(|c| c.0 <= digits) {
                chars.next();
            }
        } else if s.starts_with(['#', '>']) || s.starts_with(['-', '+']) && after(1) || s.starts_with("---") || s.starts_with("===") || s.starts_with('=') && s.trim_matches('=').is_empty() {
            o.push('\\');
        }
    }
    let mut before = ' ';
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|x| x.1);
        let escape = match c {
            '\\' => next.is_none_or(|n| n.is_ascii_punctuation()),
            '`' => true,
            // Only a star or line that could open or close emphasis.
            '*' => !(before.is_whitespace() && next.is_none_or(char::is_whitespace)),
            '_' => !(before.is_alphanumeric() && next.is_some_and(char::is_alphanumeric)) && !(before.is_whitespace() && next.is_none_or(char::is_whitespace)),
            '[' => s[i..].find(']').is_some_and(|k| s[i + k + 1..].starts_with(['(', '[', ':'])),
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            '&' => s[i + 1..].find(';').is_some_and(|k| k > 0 && k < 10 && s[i + 1..i + 1 + k].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#')),
            '~' => next == Some('~') || before == '~',
            _ => false,
        };
        if escape {
            o.push('\\');
        }
        o.push(c);
        before = c;
    }
}

/// The text of a block with its bold, italic and linked parts.
fn inline(o: &mut String, text: &str, marks: &[Mark], start: bool) {
    let mut at = 0;
    for m in marks {
        if m.from < at || m.to > text.len() || !text.is_char_boundary(m.from) || !text.is_char_boundary(m.to) || m.from >= m.to {
            continue;
        }
        escape(o, &text[at..m.from], start && at == 0);
        let stars = match (m.bold, m.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            _ => "",
        };
        if !m.link.is_empty() {
            o.push('[');
        }
        o.push_str(stars);
        escape(o, &text[m.from..m.to], false);
        o.push_str(stars);
        if !m.link.is_empty() {
            o.push_str("](");
            for c in m.link.chars() {
                match c {
                    ' ' => o.push_str("%20"),
                    '(' => o.push_str("%28"),
                    ')' => o.push_str("%29"),
                    '<' => o.push_str("%3C"),
                    '>' => o.push_str("%3E"),
                    c if c.is_control() => {}
                    c => o.push(c),
                }
            }
            o.push(')');
        }
        at = m.to;
    }
    escape(o, &text[at..], start && at == 0);
}

fn cell(o: &mut String, s: &str) {
    let mut t = String::new();
    escape(&mut t, s.trim(), false);
    for c in t.chars() {
        match c {
            '|' => o.push_str("\\|"),
            '\n' => o.push_str("<br>"),
            c => o.push(c),
        }
    }
}

fn table(o: &mut String, b: &Block) {
    if !b.caption.is_empty() && b.marker.is_empty() {
        // The caption stands as a paragraph of its own, if the page has it so.
    }
    let cols = b.rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    // Several rows of headings make one: Markdown has no more.
    let head = b.header.clamp(1, b.rows.len().max(1));
    let mut first = vec![String::new(); cols];
    for row in b.rows.iter().take(head) {
        for (k, c) in row.iter().enumerate() {
            if !c.is_empty() {
                if !first[k].is_empty() {
                    first[k].push(' ');
                }
                first[k].push_str(c);
            }
        }
    }
    let row = |o: &mut String, r: &[String]| {
        o.push('|');
        for k in 0..cols {
            o.push(' ');
            cell(o, r.get(k).map_or("", |s| s));
            o.push_str(" |");
        }
    };
    row(o, &first);
    o.push_str("\n|");
    o.push_str(&" --- |".repeat(cols));
    for r in b.rows.iter().skip(head) {
        o.push('\n');
        row(o, r);
    }
}

pub fn markdown(blocks: &[Block]) -> String {
    let mut o = String::new();
    // Under a title, headings are one level further down.
    let down = blocks.iter().any(|b| b.kind == Kind::Title) as u8;
    let mut last = None;
    for b in blocks {
        if matches!(b.kind, Kind::Header | Kind::Footer) || b.text.is_empty() && b.kind != Kind::Table && b.marker.is_empty() {
            continue;
        }
        if !o.is_empty() {
            o.push_str(if b.kind == Kind::ListItem && last == Some(Kind::ListItem) { "\n" } else { "\n\n" });
        }
        last = Some(b.kind);
        match b.kind {
            Kind::Title | Kind::Heading => {
                let level = if b.kind == Kind::Title { 1 } else { (b.level.max(1) + down).min(6) };
                o.extend(std::iter::repeat_n('#', level as usize));
                o.push(' ');
                inline(&mut o, &b.text, &b.marks, false);
            }
            Kind::ListItem => {
                let level = b.level.clamp(1, 6) as usize;
                o.extend(std::iter::repeat_n("  ", level - 1));
                let m = &b.marker;
                let digits = m.trim_end_matches(['.', ')']);
                if m == "•" {
                    o.push_str("- ");
                } else if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) && m.len() == digits.len() + 1 {
                    o.push_str(m);
                    o.push(' ');
                } else {
                    o.push_str("- ");
                    escape(&mut o, m, false);
                    o.push(' ');
                }
                inline(&mut o, &b.text, &b.marks, false);
            }
            Kind::Table => table(&mut o, b),
            Kind::Code => {
                // A fence longer than any inside.
                let mut n = 3;
                while b.text.contains(&"`".repeat(n)) && n < 40 {
                    n += 1;
                }
                let fence = "`".repeat(n);
                o.push_str(&fence);
                o.push('\n');
                o.push_str(&b.text);
                o.push('\n');
                o.push_str(&fence);
            }
            _ => inline(&mut o, &b.text, &b.marks, true),
        }
    }
    o.push('\n');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        for (text, want) in [
            ("# of items", "\\# of items"),
            ("1999. A year", "1999\\. A year"),
            ("- 5 degrees", "\\- 5 degrees"),
            ("a*b and _x_ but snake_case", "a\\*b and \\_x\\_ but snake_case"),
            ("2 * 3 < 4 & more", "2 * 3 < 4 & more"),
            ("<div> &amp; [a](b) [1]", "\\<div> \\&amp; \\[a](b) [1]"),
        ] {
            let mut o = String::new();
            escape(&mut o, text, true);
            assert_eq!(o, want, "{text}");
        }
    }
}
