//! Blocks as Markdown.

use crate::blocks::{Block, Kind};

pub fn markdown(blocks: &[Block]) -> String {
    let mut o = String::new();
    for b in blocks {
        if matches!(b.kind, Kind::Header | Kind::Footer) {
            continue;
        }
        if !o.is_empty() {
            o.push_str("\n\n");
        }
        o.push_str(&b.text);
    }
    o.push('\n');
    o
}
