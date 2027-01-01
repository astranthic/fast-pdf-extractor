//! Pages that are pictures of text (scans): which they are, and what they are
//! made of. Reading the pictures is the caller's job (`_ocr.py`).
//!
//! The engine does not draw. A scan is one or several pictures placed on the
//! page, so they are taken from the file as they are, with their places.

use crate::doc::{Doc, Page as DocPage};
use crate::layout::{self, Char, Gap, Page};
use crate::{image, jbig2, lex};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

/// Pages whose pictures have fewer samples than this, all together, hold no
/// page of text.
const PIXELS: u64 = 100_000;
/// A single picture may not be larger.
const LARGEST: usize = 1 << 26;
/// A page with more pictures than this is not put together from all of them.
const PIECES: usize = 4096;

pub struct Scan<'d> {
    doc: Doc<'d>,
    /// Picture samples that may still be decoded, so that a small file cannot
    /// ask for hours of work.
    samples: AtomicI64,
}

/// A picture as the caller can decode it.
pub struct Raster {
    /// `g`: 8-bit grey samples; `j`: JPEG; `k`: JPEG 2000; `t`: TIFF (fax).
    pub kind: u8,
    pub width: usize,
    pub height: usize,
    /// Black and white are to be swapped after decoding.
    pub invert: bool,
    /// Not a picture but a stencil: paint where the decoded sample is black.
    pub stencil: bool,
    pub data: Vec<u8>,
    /// What of the picture is painted: a soft mask or a stencil.
    pub mask: Option<Box<Raster>>,
}

impl Raster {
    /// `kind, flags, width, height, length, data`, then the mask the same way.
    pub fn pack(&self, out: &mut Vec<u8>) {
        out.push(self.kind);
        out.push(self.invert as u8 | (self.stencil as u8) << 1 | (self.mask.is_some() as u8) << 2);
        for v in [self.width, self.height, self.data.len()] {
            out.extend((v.min(u32::MAX as usize) as u32).to_le_bytes());
        }
        out.extend_from_slice(&self.data);
        if let Some(m) = &self.mask {
            m.pack(out);
        }
    }
}

impl<'d> Scan<'d> {
    pub fn open(data: &'d [u8]) -> Result<Scan<'d>, &'static str> {
        let doc = Doc::open(data)?;
        let samples = AtomicI64::new(((1 << 30) + data.len() as i64 * 4000).min(1 << 36));
        Ok(Scan { doc, samples })
    }

    /// The pages that are to be read, as lines of tab-separated fields:
    ///
    /// ```text
    /// P page width height
    /// I object a b c d e f x0 y0 x1 y1 colour    a picture, in paint order
    /// T x0 y0 x1 y1 text                         a line of the page's own text
    /// ```
    ///
    /// The matrix `a..f` takes the unit square of the picture to the page (first
    /// row at 1), `x0..y1` is the part that is not clipped away.
    pub fn plan(&'d self, threads: usize) -> String {
        let doc = &self.doc;
        let list = doc.numbered_pages();
        let mut seen = HashMap::new();
        // A born-digital file ends here: nothing is decoded or interpreted.
        let maybe: Vec<usize> = (0..list.len()).filter(|&k| pixels(doc, list[k].1.resources, 0, &mut seen) >= PIXELS).collect();
        if maybe.is_empty() {
            return String::new();
        }
        let fonts = layout::Fonts::default();
        let nav = crate::nav::Nav::new(doc, &list);
        let cores = if cfg!(target_family = "wasm") { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()) };
        let n = if threads == 0 { cores.min(maybe.len().div_ceil(4)) } else { threads }.clamp(1, maybe.len());
        let one = |k: usize, p: &DocPage<'d>| describe(k, &layout::page(doc, p, &fonts, &nav));
        let mut out: Vec<String> = vec![String::new(); maybe.len()];
        std::thread::scope(|s| {
            let mut lots: Vec<Vec<(usize, &mut String)>> = (0..n).map(|_| Vec::new()).collect();
            for (i, o) in out.iter_mut().enumerate() {
                lots[i % n].push((maybe[i], o));
            }
            for lot in lots {
                let (one, list) = (&one, &list);
                let work = move || lot.into_iter().for_each(|(k, o)| *o = one(k, &list[k].1));
                if n == 1 {
                    work();
                } else {
                    s.spawn(work);
                }
            }
        });
        out.concat()
    }

    /// The picture in object `num`, or `None` if it cannot be had.
    pub fn picture(&self, num: u32) -> Option<Raster> {
        self.raster(num, false)
    }

    fn raster(&self, num: u32, is_mask: bool) -> Option<Raster> {
        let doc = &self.doc;
        let (dict, data, codec) = doc.picture(num)?;
        let int = |k: &[u8]| doc.get(dict, k).and_then(lex::num).unwrap_or(0.0).max(0.0) as usize;
        let (w, h) = (int(b"Width"), int(b"Height"));
        let pixels = w.checked_mul(h).filter(|&n| n > 0 && n <= LARGEST)?;
        if self.samples.fetch_sub(pixels as i64, Relaxed) < pixels as i64 {
            return None;
        }
        let flip = doc.get(dict, b"Decode").and_then(|a| lex::array(a).next().and_then(lex::num)).is_some_and(|v| v >= 1.0);
        let stencil = doc.get(dict, b"ImageMask").is_some_and(|v| v.starts_with(b"true"));
        let mut out = Raster { kind: b'g', width: w, height: h, invert: false, stencil, data: Vec::new(), mask: None };
        match codec {
            Some((name, parms)) => match &name[..] {
                b"DCTDecode" | b"DCT" => {
                    // A single ink: full ink is black.
                    out.invert = flip ^ one_ink(doc, dict);
                    out.kind = b'j';
                    out.data = if flip { data } else { image::plain_cmyk(data) };
                }
                b"JPXDecode" => (out.kind, out.data) = (b'k', data),
                b"CCITTFaxDecode" | b"CCF" => {
                    out.invert = flip;
                    out.kind = b't';
                    out.data = image::fax(doc, &data, &parms, w, h);
                }
                b"JBIG2Decode" => {
                    let mut globals = Vec::new();
                    if let Some((n, _)) = lex::get(&parms, b"JBIG2Globals").and_then(|r| lex::reference(r, 0)) {
                        doc.stream(n, &mut globals, 1 << 26)?;
                    }
                    let page = jbig2::decode(&globals, &data, w, h)?;
                    // In JBIG2 a set bit is black, in a PDF sample white.
                    out.data = page.gray();
                    if flip {
                        out.data.iter_mut().for_each(|v| *v = !*v);
                    }
                }
                _ => return None,
            },
            None => out.data = image::gray(doc, dict, &data, w, h, stencil)?,
        }
        if !is_mask && !stencil {
            let mask = lex::get(dict, b"SMask").or_else(|| lex::get(dict, b"Mask"));
            if let Some((n, _)) = mask.and_then(|m| lex::reference(m, 0)) {
                out.mask = self.raster(n, true).map(Box::new);
            }
        }
        Some(out)
    }
}

/// A grey JPEG in a space of one ink (Separation, DeviceN).
fn one_ink(doc: &Doc, dict: &[u8]) -> bool {
    let space = doc.get(dict, b"ColorSpace").unwrap_or(b"");
    let mut it = lex::array(space);
    match it.next().and_then(lex::name) {
        Some(b"Separation") => true,
        Some(b"DeviceN") => it.next().is_some_and(|a| lex::array(doc.resolve(a)).count() == 1),
        _ => false,
    }
}

/// The samples of the pictures that these resources name, up to `PIXELS`.
fn pixels(doc: &Doc, resources: &[u8], depth: usize, seen: &mut HashMap<u32, u64>) -> u64 {
    let Some(all) = doc.get(resources, b"XObject") else { return 0 };
    let mut sum = 0u64;
    for (_, v) in lex::dict(all) {
        let Some((n, _)) = lex::reference(v, 0) else { continue };
        let own = match seen.get(&n) {
            Some(&s) => s,
            None => {
                if !doc.spend(256) {
                    break;
                }
                seen.insert(n, 0); // a form that names itself
                let d = doc.obj(n);
                let int = |k: &[u8]| doc.get(d, k).and_then(lex::num).unwrap_or(0.0).max(0.0) as u64;
                let s = match doc.get(d, b"Subtype").and_then(lex::name) {
                    Some(b"Image") => int(b"Width").saturating_mul(int(b"Height")),
                    Some(b"Form") if depth < 6 => doc.get(d, b"Resources").map_or(0, |r| pixels(doc, r, depth + 1, seen)),
                    _ => 0,
                };
                seen.insert(n, s);
                s
            }
        };
        sum = sum.saturating_add(own);
        if sum >= PIXELS {
            break;
        }
    }
    sum
}

/// The plan of one page; empty if it is not to be read.
fn describe(number: usize, p: &Page) -> String {
    let pictures: Vec<_> = p.pictures.iter().filter(|x| x.object != 0).take(PIECES).collect();
    if !to_read(p) {
        return String::new();
    }
    let mut o = format!("P\t{number}\t{}\t{}\n", p.width, p.height);
    for x in &pictures {
        let [a, b, c, d, e, f] = x.matrix;
        let [x0, y0, x1, y1] = x.bbox;
        let _ = writeln!(o, "I\t{}\t{a}\t{b}\t{c}\t{d}\t{e}\t{f}\t{x0}\t{y0}\t{x1}\t{y1}\t{}", x.object, x.color);
    }
    for (b, text) in lines(p, false) {
        if !garbage(&text) {
            let _ = writeln!(o, "T\t{}\t{}\t{}\t{}\t{}", b[0], b[1], b[2], b[3], text);
        }
    }
    o
}

/// How much of the page lies under pictures, from 0 to 1.
fn coverage(p: &Page) -> f32 {
    const N: usize = 40;
    let mut cells = [false; N * N];
    let (sx, sy) = (N as f32 / p.width.max(1.0), N as f32 / p.height.max(1.0));
    for x in p.pictures.iter().filter(|x| x.object != 0).take(PIECES) {
        let [x0, y0, x1, y1] = x.bbox;
        // The cells whose middle is under the picture.
        let span = |a: f32, b: f32, s: f32| ((a * s - 0.5).ceil().max(0.0) as usize).min(N)..((b * s - 0.5).floor() + 1.0).clamp(0.0, N as f32) as usize;
        for j in span(y0, y1, sy) {
            for i in span(x0, x1, sx) {
                cells[j * N + i] = true;
            }
        }
    }
    cells.iter().filter(|&&c| c).count() as f32 / (N * N) as f32
}

/// Is this a page whose words are in its pictures?
fn to_read(p: &Page) -> bool {
    let cover = coverage(p);
    if cover < 0.15 {
        return false;
    }
    let on = |c: &&Char| c.x0 < p.width && c.x1 > 0.0 && c.y > 0.0 && c.y - c.size < p.height;
    let chars = |hidden| p.chars.iter().filter(on).filter(|c| c.hidden == hidden && !c.ch.is_whitespace()).count();
    let (seen, unseen) = (chars(false), chars(true));
    // Hardly a word of its own: a scan, or a receipt or photo of one on a page.
    if seen + unseen < 10 {
        return true;
    }
    if cover < 0.5 {
        return false;
    }
    // Text that was set, not scanned. Over the whole page it may also be the
    // layer of an earlier reading, drawn under the picture.
    let text = |hidden| lines(p, hidden).into_iter().map(|l| l.1 + " ").collect::<String>();
    if seen >= 200 {
        return cover > 0.8 && garbage(&text(false));
    }
    // The layer of an earlier reading is kept if it is any good.
    unseen < 20 || garbage(&text(true))
}

/// The lines of the page's characters, visible or invisible ones.
fn lines(p: &Page, hidden: bool) -> Vec<([f32; 4], String)> {
    let mut out: Vec<([f32; 4], String)> = Vec::new();
    let mut fresh = true;
    for c in p.chars.iter().filter(|c| c.hidden == hidden && c.x0 < p.width && c.x1 > 0.0 && c.y > 0.0 && c.y - c.size < p.height) {
        let b = [c.x0, c.y - 0.8 * c.size, c.x1, c.y + 0.2 * c.size];
        if c.gap == Gap::Jump || fresh {
            fresh = false;
            out.push((b, String::new()));
        }
        let Some((all, text)) = out.last_mut() else { continue };
        if c.gap == Gap::Space {
            text.push(' ');
        }
        if !c.ch.is_control() && !c.ch.is_whitespace() {
            text.push(c.ch);
            *all = [all[0].min(b[0]), all[1].min(b[1]), all[2].max(b[2]), all[3].max(b[3])];
        }
    }
    out.retain(|l| !l.1.is_empty());
    out
}

/// Text that no one wrote: the leavings of a poor earlier reading, or a font
/// that does not say what its glyphs mean. Sure signs only.
pub fn garbage(text: &str) -> bool {
    let (mut words, mut bad, mut letters) = (0usize, 0usize, 0usize);
    for w in text.split_whitespace() {
        let (mut n, mut plain, mut odd, mut broken, mut turns) = (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut digit = None;
        for c in w.chars() {
            n += 1;
            if c.is_alphanumeric() || mark(c) {
                plain += 1;
                if c.is_ascii() && digit.is_some_and(|d| d != c.is_ascii_digit()) {
                    turns += 1;
                }
                digit = c.is_ascii().then(|| c.is_ascii_digit());
            } else if c == '\u{fffd}' || c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c) {
                broken += 1;
            } else if !".,;:'\"()[]{}-/?!%$&@_+=*#<>|§°€£¥·•–—‘’“”„«»‹›…،؛؟。、，：；（）".contains(c) {
                odd += 1;
            }
        }
        words += 1;
        letters += (n == 1 && w.chars().all(|c| c.is_ascii_alphabetic())) as usize;
        // Rules and leader dots are not words either way.
        bad += (broken > 0 || odd >= 2 || turns >= 4 || odd == 1 && plain * 2 < n && n > 2) as usize;
    }
    words >= 8 && (bad * 10 > words * 3 || letters * 2 > words)
}

/// Vowel marks of Arabic, Hebrew, Indic and Thai writing, and accents.
fn mark(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36f | 0x591..=0x5c7 | 0x610..=0x61a | 0x64b..=0x65f | 0x6d6..=0x6ed | 0x900..=0xdff | 0xe31..=0xe4e)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of one page with these objects behind the page's content.
    fn file(content: &str, images: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let names: String = (0..images.len()).map(|k| format!("/I{k} {} 0 R ", 6 + k)).collect();
        let mut f = format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</XObject<<{names}>>/Font<</F 5 0 R>>>>>>endobj\n\
             5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
             4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n",
            content.len()
        )
        .into_bytes();
        for (k, (dict, data)) in images.iter().enumerate() {
            f.extend(format!("{} 0 obj<</Type/XObject/Subtype/Image {dict}/Length {}>>stream\n", 6 + k, data.len()).bytes());
            f.extend(data);
            f.extend(b"\nendstream endobj\n");
        }
        f.extend(b"trailer<</Root 1 0 R>>\n");
        f
    }

    fn grey(w: usize, h: usize) -> (String, Vec<u8>) {
        (format!("/Width {w}/Height {h}/BitsPerComponent 8/ColorSpace/DeviceGray"), vec![200; w * h])
    }

    fn plan(f: &[u8]) -> String {
        Scan::open(f).ok().unwrap().plan(1)
    }

    const FULL: &str = "q 600 0 0 800 0 0 cm /I0 Do Q";

    #[test]
    fn a_page_under_a_picture_is_read() {
        let (d, data) = grey(400, 500);
        let f = file(FULL, &[(&d, data)]);
        let p = plan(&f);
        assert!(p.starts_with("P\t0\t600\t800\nI\t6\t600\t0\t0\t-800\t0\t800\t"), "{p}");
        let r = Scan::open(&f).ok().unwrap().picture(6).unwrap();
        assert_eq!((r.kind, r.width, r.height, r.data.len()), (b'g', 400, 500, 200_000));
    }

    #[test]
    fn a_page_with_its_own_text_is_not() {
        let (d, data) = grey(400, 500);
        let line = "(The quick brown fox jumps over the lazy dog and keeps running.) Tj 0 -12 Td ".repeat(5);
        let f = file(&format!("{FULL} BT /F 9 Tf 20 700 Td {line}ET"), &[(&d, data.clone())]);
        assert_eq!(plan(&f), "");
        // A small figure on a page without text is no page of text.
        let f = file("q 100 0 0 80 0 0 cm /I0 Do Q", &[(&d, data)]);
        assert_eq!(plan(&f), "");
        assert_eq!(plan(&file("BT /F 9 Tf 20 700 Td (Born digital.) Tj ET", &[])), "");
    }

    #[test]
    fn an_earlier_reading_is_kept_unless_it_is_garbage() {
        let (d, data) = grey(400, 500);
        let good = "This page was read before and the words in its hidden layer are fine to keep.";
        let f = file(&format!("{FULL} BT 3 Tr /F 9 Tf 20 700 Td ({good}) Tj ET"), &[(&d, data.clone())]);
        assert_eq!(plan(&f), "");
        let bad = "~^}{ 1l~|^ \\\\`~ t^^e q~`x }{| ^^~ i~~l ``^` ~}^ c0m^~ ^~a";
        let f = file(&format!("{FULL} BT 3 Tr /F 9 Tf 20 700 Td ({bad}) Tj ET"), &[(&d, data)]);
        assert!(plan(&f).starts_with("P\t0"));
    }

    #[test]
    fn a_stamp_on_a_scan_is_kept_beside_the_reading() {
        let (d, data) = grey(400, 500);
        let f = file(&format!("{FULL} BT /F 9 Tf 20 700 Td (Received 3 May) Tj ET"), &[(&d, data)]);
        assert!(plan(&f).contains("\tReceived 3 May\n"));
    }

    #[test]
    fn what_is_no_text() {
        assert!(!garbage("The total of 1,234.50 € (incl. 19% VAT) is due on 2026-01-31; see §4."));
        assert!(!garbage("هذا نص عربي عادي يقرأ من اليمين إلى اليسار بشكل صحيح تماما"));
        assert!(!garbage("a1 b2 c3 x = y + z"));
        assert!(garbage("t h e  q u i c k  b r o w n  f o x"));
        assert!(garbage("~^ }{| ^~ \u{fffd}\u{fffd} ¬¤ ^` ~} |¦ ¤¬ word"));
    }

    #[test]
    fn huge_claims_are_refused() {
        let f = file(FULL, &[("/Width 2000000/Height 2000000/BitsPerComponent 1/ColorSpace/DeviceGray", vec![0; 4])]);
        assert!(Scan::open(&f).ok().unwrap().picture(6).is_none());
    }
}
