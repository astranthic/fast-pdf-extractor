//! What the words say: list markers, numbering, captions, sentences.

/// "•", "3.", "(a)": the start of a list item, and whether it is a bullet.
/// `word` is the first word of a line that has more after it.
pub fn marker(word: &str) -> Option<(String, bool)> {
    let mut chars = word.chars();
    let first = chars.next()?;
    if chars.next().is_none() {
        // Symbol fonts have their bullets where Unicode leaves room to them.
        if matches!(first, '\u{e000}'..='\u{f8ff}') {
            return Some(("•".into(), true));
        }
        return matches!(first, '•' | '◦' | '▪' | '▫' | '‣' | '⁃' | '∙' | '·' | '●' | '○' | '■' | '□' | '◆' | '◇' | '➢' | '➤' | '►' | '▶' | '✓' | '✔' | '✗' | '❖' | '–' | '—' | '*' | '-' | '−' | '∗' | '⋄' | '◾' | '🞄').then(|| (word.into(), true));
    }
    let inner = word.strip_prefix('(').or_else(|| word.strip_prefix('['));
    let close = word.chars().next_back()?;
    if !matches!(close, '.' | ')' | ']') || word.len() > 8 {
        return None;
    }
    if inner.is_some() && close == '.' {
        return None;
    }
    let n = inner.unwrap_or(word);
    let n = n.get(..n.len() - 1)?;
    let digits = !n.is_empty() && n.len() <= 3 && n.bytes().all(|c| c.is_ascii_digit());
    let letter = n.chars().count() == 1 && n.chars().all(char::is_alphabetic);
    let roman = !n.is_empty() && n.len() <= 5 && (n.bytes().all(|c| b"ivx".contains(&c)) || n.bytes().all(|c| b"IVX".contains(&c)));
    let twice = n.len() == 2 && n.as_bytes()[0] == n.as_bytes()[1] && n.bytes().all(|c| c.is_ascii_lowercase());
    (digits || letter || roman || twice && close == ')').then(|| (word.into(), false))
}

/// "2.1" or "4.02." at the start of a heading: how many parts it has.
pub fn numbering(word: &str) -> Option<u8> {
    let w = word.strip_suffix('.').unwrap_or(word);
    let mut parts = 0;
    for (k, p) in w.split('.').enumerate() {
        let letter = k == 0 && p.len() == 1 && p.bytes().all(|c| c.is_ascii_uppercase());
        if !(letter || !p.is_empty() && p.len() <= 3 && p.bytes().all(|c| c.is_ascii_digit())) {
            return None;
        }
        parts += 1;
    }
    // A lone letter is a word ("A"), and so is a year.
    let lone = parts == 1 && !w.bytes().all(|c| c.is_ascii_digit());
    (parts >= 1 && parts <= 6 && !lone).then_some(parts)
}

/// "ARTICLE II", "Section 4.02", "Chapter 3": a heading that says what it is.
/// Gives how high it ranks, 1 the highest.
pub fn named_heading(text: &str) -> Option<u8> {
    // "§ 305. Duration", "§305."
    if let Some(rest) = text.strip_prefix('§') {
        return rest.trim_start_matches(['§', ' ']).starts_with(|c: char| c.is_ascii_digit()).then_some(3);
    }
    if let Some(rank) = cjk_heading(text) {
        return Some(rank);
    }
    let mut w = text.split_whitespace();
    let (name, number) = (w.next()?, w.next()?);
    // "CHAPTER 4—COPYRIGHT NOTICE"
    let number = number.split(['—', '–', ':']).next().unwrap_or(number);
    let rank = match name {
        "PART" | "Part" | "CHAPTER" | "Chapter" | "BOOK" | "TITLE" => 1,
        "ARTICLE" | "Article" | "SCHEDULE" | "ANNEX" | "Annex" | "APPENDIX" | "Appendix" => 2,
        "SECTION" | "Section" => 3,
        "Kapitel" | "Chapitre" | "Capítulo" | "CHAPITRE" | "Teil" => 1,
        "الفصل" | "الباب" => 1,
        "المادة" => 3,
        _ => return None,
    };
    let n = number.trim_end_matches(['.', ':', ',', '—', '–', '-']);
    let roman = !n.is_empty() && n.len() <= 7 && n.bytes().all(|c| b"IVXLC".contains(&c));
    let digits = n.starts_with(|c: char| c.is_ascii_digit()) && n.len() <= 8;
    let letter = n.len() == 1 && n.bytes().all(|c| c.is_ascii_uppercase());
    // "Section 3 of the Act says" is a sentence.
    let after = w.next().is_none_or(|a| !a.starts_with(|c: char| c.is_lowercase()));
    ((roman || digits || letter) && after).then_some(rank)
}

/// "第三章", "（二）", "四、": how Chinese and Japanese number their headings.
fn cjk_heading(text: &str) -> Option<u8> {
    let figure = |c: char| "〇一二三四五六七八九十百零".contains(c) || c.is_numeric();
    let mut c = text.chars();
    let first = c.next()?;
    if text.ends_with(['。', '；', '，', '：']) || text.chars().count() > 40 {
        return None;
    }
    let after = |c: std::str::Chars| c.skip_while(|&c| figure(c)).next();
    match first {
        '第' => match after(c) {
            Some('章' | '編' | '编' | '部') => Some(1),
            Some('节' | '節') => Some(2),
            Some('条' | '條') => Some(3),
            _ => None,
        },
        '（' | '(' => (c.clone().next().is_some_and(figure) && matches!(after(c), Some('）' | ')'))).then_some(3),
        _ => (figure(first) && !first.is_ascii() && after(c) == Some('、')).then_some(2),
    }
}

/// "Figure 3:", "Fig. 2.", "Table 4" and the like in several languages.
pub fn caption(text: &str) -> bool {
    const NAMES: [&str; 28] = [
        "Figure ", "FIGURE ", "Fig. ", "Fig.", "FIG. ", "Table ", "TABLE ", "Tab. ", "Abbildung ", "Abb. ", "Tabelle ", "Figura ", "Tableau ", "Cuadro ", "Tabla ", "Tabela ", "Gambar ", "Jadual ",
        "Rajah ", "Рис. ", "Рисунок ", "Таблица ", "图", "圖", "表", "شكل ", "جدول ", "الشكل ",
    ];
    NAMES.iter().any(|n| {
        let Some(rest) = text.strip_prefix(n) else { return false };
        let rest = rest.trim_start();
        let digits = rest.chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-') || matches!(c, '١'..='٩')).count();
        let number = digits > 0 && rest.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '١'..='٩'));
        let roman = rest.starts_with(['I', 'V', 'X']) && rest.split(|c: char| !"IVX".contains(c)).nth(1).is_some();
        let after: String = rest.chars().skip_while(|c| !c.is_whitespace() && !matches!(c, ':' | '|' | '—' | '：')).collect();
        // "Figure 3 shows" is a sentence about it.
        let after = after.trim_start_matches([' ', ':', '|', '—', '–', '-', '.', '：']);
        (number || roman) && !after.starts_with(char::is_lowercase)
    })
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff)
}

/// Do two lines meet without a blank? (Chinese and Japanese have none.)
pub fn unspaced(before: &str, after: &str) -> bool {
    let a = before.chars().next_back();
    let b = after.chars().next();
    matches!((a, b), (Some(a), Some(b)) if cjk(a) && cjk(b) && !(0xac00..=0xd7af).contains(&(a as u32)))
}

/// Does a sentence end here, before a heading of the list of abbreviations?
fn abbreviation(word: &str) -> bool {
    let w = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    // An initial: "J. Smith".
    let mut c = w.chars();
    if let (Some(a), None) = (c.next(), c.next()) {
        return a.is_uppercase() || matches!(a, 'p' | 'v' | 'c');
    }
    // "e.g", "i.e", "U.S", "a.m".
    if w.contains('.') && w.split('.').all(|p| p.chars().count() <= 2) && w.chars().any(char::is_alphabetic) {
        return true;
    }
    const LIST: [&str; 62] = [
        "Dr", "Mr", "Mrs", "Ms", "Prof", "Sr", "Jr", "St", "Mt", "vs", "cf", "Cf", "Fig", "Figs", "fig", "figs", "Eq", "Eqs", "eq", "eqs", "No", "Nos", "Vol", "vol", "pp", "al", "Ref", "Refs", "ref", "refs", "Sec", "Secs",
        "sec", "Ch", "ch", "Art", "art", "Inc", "Ltd", "Co", "Corp", "Dept", "Univ", "approx", "resp", "viz", "Jan", "Feb", "Mar", "Apr", "Jun", "Jul", "Aug", "Sep", "Sept", "Oct", "Nov", "Dec", "Gen", "Rev", "Hon", "para",
    ];
    LIST.contains(&w)
}

/// The byte ranges of the sentences of a paragraph.
pub fn sentences(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    let push = |out: &mut Vec<(usize, usize)>, from: usize, to: usize| {
        let piece = &text[from..to];
        let start = from + piece.len() - piece.trim_start().len();
        let end = from + piece.trim_end().len();
        if end > start {
            out.push((start, end));
        }
    };
    while let Some((i, c)) = chars.next() {
        let strong = matches!(c, '。' | '！' | '？' | '؟' | '۔' | '।' | '॥' | '‼' | '⁇');
        if !(strong || matches!(c, '.' | '!' | '?' | '…')) {
            continue;
        }
        let mut end = i + c.len_utf8();
        // Closing quotes and brackets belong to it, and citations: "shown.[3]"
        while let Some(&(k, d)) = chars.peek() {
            if matches!(d, '.' | '!' | '?' | '"' | '\'' | ')' | ']' | '”' | '’' | '»' | '」' | '』' | '）' | '¹' | '²' | '³' | '⁴' | '⁵') {
                end = k + d.len_utf8();
                chars.next();
            } else if d == '[' {
                let Some(n) = text.as_bytes()[k..].iter().take(16).position(|&b| b == b']').filter(|&n| text[k + 1..k + n].chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | '–' | ' '))) else { break };
                end = k + n + 1;
                while chars.peek().is_some_and(|x| x.0 < end) {
                    chars.next();
                }
            } else {
                break;
            }
        }
        let rest = &text[end..];
        let next = rest.trim_start();
        if next.is_empty() {
            break;
        }
        if !strong {
            if next.len() == rest.len() {
                continue;
            }
            // The next one starts with a capital, a figure or a letter without case.
            let Some(start) = next.chars().find(|c| !matches!(c, '"' | '\'' | '(' | '[' | '“' | '‘' | '«' | '¿' | '¡')) else { continue };
            if start.is_lowercase() || !start.is_alphanumeric() && !matches!(start, '•' | '—' | '$' | '€' | '£') {
                continue;
            }
            if c == '.' {
                let word = text[from..i].rsplit(char::is_whitespace).next().unwrap_or("");
                // "No. 5", "p. 3" - but "in 2019. 25 people" ends.
                if abbreviation(word) {
                    continue;
                }
                // The number of a list item at the very start: "1. First".
                if word.len() <= 3 && !word.is_empty() && word.bytes().all(|c| c.is_ascii_digit()) && text[from..i].trim() == word {
                    continue;
                }
            }
        }
        push(&mut out, from, end);
        from = end;
    }
    push(&mut out, from, text.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(t: &str) -> Vec<&str> {
        sentences(t).into_iter().map(|(a, b)| &t[a..b]).collect()
    }

    #[test]
    fn splits_sentences() {
        assert_eq!(split("Dr. Smith et al. saw it. No. 5 was 3.14 m long, e.g. in the U.S. today. J. K. Rowling agreed."), ["Dr. Smith et al. saw it.", "No. 5 was 3.14 m long, e.g. in the U.S. today.", "J. K. Rowling agreed."]);
        assert_eq!(split("It works.[3] Then \"it stops.\" (See Fig. 2.) Done? Yes"), ["It works.[3]", "Then \"it stops.\"", "(See Fig. 2.)", "Done?", "Yes"]);
        assert_eq!(split("第一句。第二句！هل هذا صحيح؟ نعم."), ["第一句。", "第二句！", "هل هذا صحيح؟", "نعم."]);
        assert_eq!(split("1. First item of a list."), ["1. First item of a list."]);
        assert!(split("").is_empty());
    }

    #[test]
    fn markers_and_numbers() {
        for w in ["•", "–", "1.", "23)", "(a)", "a)", "(iv)", "[12]", "\u{f0b7}"] {
            assert!(marker(w).is_some(), "{w}");
        }
        for w in ["a", "I", "2024.", "e.g.", "(see", "1.5", "No.", "(1.)"] {
            assert!(marker(w).is_none(), "{w}");
        }
        assert_eq!(numbering("2.1"), Some(2));
        assert_eq!(numbering("4.02."), Some(2));
        assert_eq!(numbering("A.1"), Some(2));
        assert_eq!(numbering("3"), Some(1));
        assert_eq!(numbering("A"), None);
        assert_eq!(numbering("2024"), None);
        assert_eq!(named_heading("ARTICLE II DEFINITIONS"), Some(2));
        assert_eq!(named_heading("Section 4.02. Payment"), Some(3));
        assert_eq!(named_heading("Section 3 of the Act"), None);
        assert!(caption("Figure 3: A plot") && caption("Table IV Costs") && caption("Abbildung 2.1 – Aufbau"));
        assert!(!caption("Figure 3 shows the plot") && !caption("Tables are used"));
    }
}
