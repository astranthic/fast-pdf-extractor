//! JBIG2 (ITU-T T.88), the way scans in PDF files use it: black and white
//! pages of generic regions, or of symbols placed one by one.
//!
//! Everything a file claims is bounded: sizes of bitmaps, numbers of symbols
//! and instances, and the pixels that are worked on, all together.

use std::collections::HashMap;
use std::rc::Rc;

/// The largest bitmap, and the pixels one stream may make the decoder work on.
const LARGEST: usize = 1 << 26;
const WORK: u64 = 1 << 29;
/// Symbols of one dictionary and all dictionaries together.
const SYMBOLS: usize = 1 << 19;

/// One byte a pixel, 1 is black.
#[derive(Clone, Default)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Bitmap {
    fn new(width: usize, height: usize, fill: u8) -> Option<Bitmap> {
        let n = width.checked_mul(height).filter(|&n| n <= LARGEST && width < 1 << 24 && height < 1 << 24)?;
        Some(Bitmap { width, height, pixels: vec![fill; n] })
    }

    #[inline]
    fn get(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return 0;
        }
        self.pixels[y as usize * self.width + x as usize]
    }

    /// `src` combined onto this bitmap at `x, y`: OR, AND, XOR, XNOR, REPLACE.
    fn put(&mut self, src: &Bitmap, x: i64, y: i64, op: u8) {
        let x0 = x.clamp(0, self.width as i64);
        let y0 = y.clamp(0, self.height as i64);
        let x1 = x.saturating_add(src.width as i64).clamp(0, self.width as i64);
        let y1 = y.saturating_add(src.height as i64).clamp(0, self.height as i64);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let n = (x1 - x0) as usize;
        for to in y0..y1 {
            let d = &mut self.pixels[to as usize * self.width + x0 as usize..][..n];
            let s = &src.pixels[(to - y) as usize * src.width + (x0 - x) as usize..][..n];
            match op {
                0 => d.iter_mut().zip(s).for_each(|(d, s)| *d |= s),
                1 => d.iter_mut().zip(s).for_each(|(d, s)| *d &= s),
                2 => d.iter_mut().zip(s).for_each(|(d, s)| *d ^= s),
                3 => d.iter_mut().zip(s).for_each(|(d, s)| *d = (*d ^ s) ^ 1),
                _ => d.copy_from_slice(s),
            }
        }
    }

    /// As 8-bit grey samples: black ink on white.
    pub fn gray(&self) -> Vec<u8> {
        self.pixels.iter().map(|&p| p.wrapping_sub(1)).collect()
    }
}

// --- arithmetic coding (Annex E, G) ---------------------------------------------

/// Qe, the state after a more probable symbol, after a less probable one, and
/// whether that one swaps them.
#[rustfmt::skip]
const STATES: [(u16, u8, u8, u8); 47] = [
    (0x5601,1,1,1),(0x3401,2,6,0),(0x1801,3,9,0),(0x0ac1,4,12,0),(0x0521,5,29,0),(0x0221,38,33,0),
    (0x5601,7,6,1),(0x5401,8,14,0),(0x4801,9,14,0),(0x3801,10,14,0),(0x3001,11,17,0),(0x2401,12,18,0),
    (0x1c01,13,20,0),(0x1601,29,21,0),(0x5601,15,14,1),(0x5401,16,14,0),(0x5101,17,15,0),(0x4801,18,16,0),
    (0x3801,19,17,0),(0x3401,20,18,0),(0x3001,21,19,0),(0x2801,22,19,0),(0x2401,23,20,0),(0x2201,24,21,0),
    (0x1c01,25,22,0),(0x1801,26,23,0),(0x1601,27,24,0),(0x1401,28,25,0),(0x1201,29,26,0),(0x1101,30,27,0),
    (0x0ac1,31,28,0),(0x09c1,32,29,0),(0x08a1,33,30,0),(0x0521,34,31,0),(0x0441,35,32,0),(0x02a1,36,33,0),
    (0x0221,37,34,0),(0x0141,38,35,0),(0x0111,39,36,0),(0x0085,40,37,0),(0x0049,41,38,0),(0x0025,42,39,0),
    (0x0015,43,40,0),(0x0009,44,41,0),(0x0005,45,42,0),(0x0001,45,43,0),(0x5601,46,46,0),
];

/// A context: the state in the low bits, the more probable symbol in the top one.
type Cx = u8;

struct Mq<'a> {
    data: &'a [u8],
    at: usize,
    c: u32,
    a: u32,
    ct: u32,
}

impl<'a> Mq<'a> {
    fn new(data: &'a [u8]) -> Mq<'a> {
        let mut q = Mq { data, at: 0, c: 0, a: 0, ct: 0 };
        q.c = ((q.byte(0) ^ 0xff) as u32) << 16;
        q.byte_in();
        q.c <<= 7;
        q.ct -= 7;
        q.a = 0x8000;
        q
    }

    fn byte(&self, at: usize) -> u8 {
        self.data.get(at).copied().unwrap_or(0xff)
    }

    fn byte_in(&mut self) {
        if self.byte(self.at) == 0xff {
            let next = self.byte(self.at + 1);
            if next > 0x8f {
                self.ct = 8; // a marker: the data has ended
            } else {
                self.at += 1;
                self.c = self.c.wrapping_add(0xfe00 - ((next as u32) << 9));
                self.ct = 7;
            }
        } else {
            self.at += 1;
            self.c = self.c.wrapping_add(0xff00 - ((self.byte(self.at) as u32) << 8));
            self.ct = 8;
        }
    }

    #[inline]
    fn decode(&mut self, cx: &mut Cx) -> u8 {
        let (qe, nmps, nlps, switch) = STATES[(*cx & 0x7f) as usize % 47];
        let (qe, mps) = (qe as u32, *cx >> 7);
        self.a -= qe;
        let less;
        if self.c >> 16 < self.a {
            if self.a & 0x8000 != 0 {
                return mps;
            }
            less = self.a < qe;
        } else {
            self.c -= self.a << 16;
            less = self.a >= qe;
            self.a = qe;
        }
        let d = if less {
            *cx = nlps | (mps ^ switch) << 7;
            1 - mps
        } else {
            *cx = nmps | mps << 7;
            mps
        };
        loop {
            if self.ct == 0 {
                self.byte_in();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.a & 0x8000 != 0 {
                return d;
            }
        }
    }

    /// An integer (Annex A); `None` is "out of band".
    fn int(&mut self, cx: &mut [Cx; 512]) -> Option<i64> {
        let mut prev = 1usize;
        let mut bit = |q: &mut Mq, prev: &mut usize| {
            let b = q.decode(&mut cx[*prev]);
            *prev = if *prev < 256 { *prev << 1 | b as usize } else { (*prev << 1 | b as usize) & 511 | 256 };
            b as i64
        };
        let sign = bit(self, &mut prev);
        let (mut n, mut add) = (2, 0);
        for (bits, base) in [(4, 4), (6, 20), (8, 84), (12, 340), (32, 4436)] {
            if bit(self, &mut prev) == 0 {
                break;
            }
            (n, add) = (bits, base);
        }
        let mut v = 0i64;
        for _ in 0..n {
            v = v << 1 | bit(self, &mut prev);
        }
        let v = v + add;
        match (sign, v) {
            (0, v) => Some(v),
            (_, 0) => None,
            (_, v) => Some(-v),
        }
    }

    /// A symbol number of `len` bits.
    fn id(&mut self, cx: &mut [Cx], len: u32) -> usize {
        let mut prev = 1usize;
        for _ in 0..len {
            let b = self.decode(&mut cx[prev]);
            prev = prev << 1 | b as usize;
        }
        prev - (1 << len)
    }
}

/// The integer contexts of text regions and symbol dictionaries.
struct Ints {
    dt: [Cx; 512],
    fs: [Cx; 512],
    ds: [Cx; 512],
    it: [Cx; 512],
    ri: [Cx; 512],
    rdw: [Cx; 512],
    rdh: [Cx; 512],
    rdx: [Cx; 512],
    rdy: [Cx; 512],
    id: Vec<Cx>,
}

impl Ints {
    fn new(code_len: u32) -> Box<Ints> {
        let z = [0; 512];
        Box::new(Ints { dt: z, fs: z, ds: z, it: z, ri: z, rdw: z, rdh: z, rdx: z, rdy: z, id: vec![0; 2 << code_len] })
    }
}

// --- Huffman coding (Annex B) ----------------------------------------------------

struct Bits<'a> {
    data: &'a [u8],
    /// In bits.
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let b = *self.data.get(self.at / 8)?;
        let v = b >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(v as u32)
    }

    fn take(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0u32, |v, _| Some(v << 1 | self.bit()?))
    }

    fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }

    /// The bytes from here on (at a byte boundary).
    fn rest(&self) -> &[u8] {
        self.data.get(self.at / 8..).unwrap_or(b"")
    }

    fn skip(&mut self, bytes: usize) {
        self.at = self.at.saturating_add(bytes.saturating_mul(8));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Up,
    Down,
    Out,
}

#[derive(Clone, Copy)]
struct Code {
    code: u32,
    len: u8,
    range: u8,
    low: i64,
    kind: Line,
}

#[derive(Clone, Default)]
struct Table(Vec<Code>);

impl Table {
    /// Codes are given out by length, within one length in the order of lines.
    fn new(lines: impl Iterator<Item = (u8, u8, i64, Line)>) -> Option<Table> {
        let mut t: Vec<Code> = lines.map(|(len, range, low, kind)| Code { code: 0, len, range, low, kind }).collect();
        if t.iter().any(|l| l.len > 32) {
            return None;
        }
        let mut count = [0u64; 33];
        t.iter().for_each(|l| count[l.len as usize] += 1);
        count[0] = 0;
        let (mut first, mut next) = (0u64, [0u64; 33]);
        for len in 1..=32 {
            first = (first + count[len - 1]) << 1;
            next[len] = first;
        }
        t.retain(|l| l.len > 0);
        for l in &mut t {
            l.code = next[l.len as usize] as u32;
            next[l.len as usize] += 1;
        }
        t.sort_by_key(|l| (l.len, l.code));
        Some(Table(t))
    }

    /// The next value; `Some(None)` is "out of band".
    fn read(&self, b: &mut Bits) -> Option<Option<i64>> {
        let (mut code, mut len) = (0u32, 0u8);
        for l in &self.0 {
            while len < l.len {
                code = code << 1 | b.bit()?;
                len += 1;
            }
            if l.code == code {
                if l.kind == Line::Out {
                    return Some(None);
                }
                let v = b.take(l.range as u32)? as i64;
                return Some(Some(if l.kind == Line::Down { l.low - v } else { l.low + v }));
            }
        }
        None
    }

    fn value(&self, b: &mut Bits) -> Option<i64> {
        self.read(b)?
    }

    /// The tables B.1 to B.15. Lines as (prefix length, range length, lowest);
    /// then the lengths of the line downwards, upwards and "out of band".
    fn standard(n: usize) -> Table {
        type L = &'static [(u8, u8, i64)];
        #[rustfmt::skip]
        let (lines, down, up, out): (L, Option<(u8, i64)>, Option<(u8, i64)>, u8) = match n {
            1 => (&[(1,4,0),(2,8,16),(3,16,272)], None, Some((3, 65808)), 0),
            2 => (&[(1,0,0),(2,0,1),(3,0,2),(4,3,3),(5,6,11)], None, Some((6, 75)), 6),
            3 => (&[(8,8,-256),(1,0,0),(2,0,1),(3,0,2),(4,3,3),(5,6,11)], Some((8, -257)), Some((7, 75)), 6),
            4 => (&[(1,0,1),(2,0,2),(3,0,3),(4,3,4),(5,6,12)], None, Some((5, 76)), 0),
            5 => (&[(7,8,-255),(1,0,1),(2,0,2),(3,0,3),(4,3,4),(5,6,12)], Some((7, -256)), Some((6, 76)), 0),
            6 => (&[(5,10,-2048),(4,9,-1024),(4,8,-512),(4,7,-256),(5,6,-128),(5,5,-64),(4,5,-32),(2,7,0),(3,7,128),
                    (3,8,256),(4,9,512),(4,10,1024)], Some((6, -2049)), Some((6, 2048)), 0),
            7 => (&[(4,9,-1024),(3,8,-512),(4,7,-256),(5,6,-128),(5,5,-64),(4,5,-32),(4,5,0),(5,5,32),(5,6,64),
                    (4,7,128),(3,8,256),(3,9,512),(3,10,1024)], Some((5, -1025)), Some((5, 2048)), 0),
            8 => (&[(8,3,-15),(9,1,-7),(8,1,-5),(9,0,-3),(7,0,-2),(4,0,-1),(2,1,0),(5,0,2),(6,0,3),(3,4,4),(6,1,20),
                    (4,4,22),(4,5,38),(5,6,70),(5,7,134),(6,7,262),(7,8,390),(6,10,646)], Some((9, -16)), Some((9, 1670)), 2),
            9 => (&[(8,4,-31),(9,2,-15),(8,2,-11),(9,1,-7),(7,1,-5),(4,1,-3),(3,1,-1),(3,1,1),(5,1,3),(6,1,5),(3,5,7),
                    (6,2,39),(4,5,43),(4,6,75),(5,7,139),(5,8,267),(6,8,523),(7,9,779),(6,11,1291)], Some((9, -32)), Some((9, 3339)), 2),
            10 => (&[(7,4,-21),(8,0,-5),(7,0,-4),(5,0,-3),(2,2,-2),(5,0,2),(6,0,3),(7,0,4),(8,0,5),(2,6,6),(5,5,70),
                     (6,5,102),(6,6,134),(6,7,198),(6,8,326),(6,9,582),(6,10,1094),(7,11,2118)], Some((8, -22)), Some((8, 4166)), 2),
            11 => (&[(1,0,1),(2,1,2),(4,0,4),(4,1,5),(5,1,7),(5,2,9),(6,2,13),(7,2,17),(7,3,21),(7,4,29),(7,5,45),
                     (7,6,77)], None, Some((7, 141)), 0),
            12 => (&[(1,0,1),(2,0,2),(3,1,3),(5,0,5),(5,1,6),(6,1,8),(7,0,10),(7,1,11),(7,2,13),(7,3,17),(7,4,25),
                     (8,5,41)], None, Some((8, 73)), 0),
            13 => (&[(1,0,1),(3,0,2),(4,0,3),(5,0,4),(4,1,5),(3,3,7),(6,1,15),(6,2,17),(6,3,21),(6,4,29),(6,5,45),
                     (7,6,77)], None, Some((7, 141)), 0),
            14 => (&[(3,0,-2),(3,0,-1),(1,0,0),(3,0,1),(3,0,2)], None, None, 0),
            _ => (&[(7,4,-24),(6,2,-8),(5,1,-4),(4,0,-2),(3,0,-1),(1,0,0),(3,0,1),(4,0,2),(5,1,3),(6,2,5),(7,4,9)],
                  Some((7, -25)), Some((7, 25)), 0),
        };
        let all = lines
            .iter()
            .map(|&(p, r, v)| (p, r, v, Line::Up))
            .chain(down.map(|(p, v)| (p, 32, v, Line::Down)))
            .chain(up.map(|(p, v)| (p, 32, v, Line::Up)))
            .chain((out > 0).then_some((out, 0, 0, Line::Out)));
        Table::new(all).unwrap_or_default()
    }

    /// A table segment (B.2).
    fn custom(data: &[u8]) -> Option<Table> {
        let &flags = data.first()?;
        let low = i32::from_be_bytes(data.get(1..5)?.try_into().ok()?) as i64;
        let high = i32::from_be_bytes(data.get(5..9)?.try_into().ok()?) as i64;
        let (out, ps, rs) = (flags & 1 == 1, (flags >> 1 & 7) as u32 + 1, (flags >> 4 & 7) as u32 + 1);
        let mut b = Bits { data: data.get(9..)?, at: 0 };
        let mut lines = Vec::new();
        let mut cur = low;
        while cur < high {
            let p = b.take(ps)? as u8;
            let r = b.take(rs)?;
            if r > 32 || lines.len() > 1 << 16 {
                return None;
            }
            lines.push((p, r as u8, cur, Line::Up));
            cur += 1i64 << r;
        }
        lines.push((b.take(ps)? as u8, 32, low - 1, Line::Down));
        lines.push((b.take(ps)? as u8, 32, high, Line::Up));
        if out {
            lines.push((b.take(ps)? as u8, 0, 0, Line::Out));
        }
        Table::new(lines.into_iter())
    }
}

// --- MMR (T.6) -----------------------------------------------------------------------

#[rustfmt::skip]
const WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 110101 101010 \
101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 \
00011011 00010010 00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 00101101 00000100 \
00000101 00001010 00001011 01010010 01010011 01010100 01010101 00100100 00100101 01011000 01011001 01011010 01011011 01001010 \
01001011 00110010 00110011 00110100 11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 011001100 \
011001101 011010010 011010011 011010100 011010101 011010110 011010111 011011000 011011001 011011010 011011011 010011000 \
010011001 010011010 011000 010011011";
#[rustfmt::skip]
const BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 00000111 000011000 \
0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 00000110111 00000101000 00000010111 00000011000 \
000011001010 000011001011 000011001100 000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 \
000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 000011011010 000011011011 \
000001010100 000001010101 000001010110 000001010111 000001100100 000001100101 000001010010 000001010011 000000100100 \
000000110111 000000111000 000000100111 000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 \
000001100110 000001100111 0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 000000110101 \
0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 0000001110010 0000001110011 \
0000001110100 0000001110101 0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 \
0000001011010 0000001011011 0000001100100 0000001100101";
#[rustfmt::skip]
const BOTH: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 000000010101 000000010110 \
000000010111 000000011100 000000011101 000000011110 000000011111";

/// The next 13 bits -> (run, length of the code).
fn runs(codes: &str) -> Vec<(u16, u8)> {
    let mut t = vec![(0u16, 0u8); 1 << 13];
    let own = codes.split_whitespace().enumerate().map(|(i, c)| (if i < 64 { i as u16 } else { (i as u16 - 63) * 64 }, c));
    let both = BOTH.split_whitespace().enumerate().map(|(i, c)| (1792 + 64 * i as u16, c));
    for (run, code) in own.chain(both) {
        let len = code.len() as u8;
        let v = usize::from_str_radix(code, 2).unwrap_or(0) << (13 - len);
        t[v..v + (1 << (13 - len))].fill((run, len));
    }
    t
}

/// Decodes a bitmap coded with MMR; returns the bytes it took.
fn mmr(data: &[u8], out: &mut Bitmap) -> Option<usize> {
    static TABLES: std::sync::OnceLock<[Vec<(u16, u8)>; 2]> = std::sync::OnceLock::new();
    let tables = TABLES.get_or_init(|| [runs(WHITE), runs(BLACK)]);
    let w = out.width;
    let mut at = 0usize;
    let peek = |at: usize| {
        let b = |k: usize| data.get(at / 8 + k).copied().unwrap_or(0) as u32;
        (b(0) << 16 | b(1) << 8 | b(2)) >> (11 - at % 8) & 0x1fff
    };
    // Where the colour changes on the line above, and on this one.
    let mut above: Vec<usize> = vec![w, w, w, w];
    let mut here: Vec<usize> = Vec::new();
    for y in 0..out.height {
        here.clear();
        // `a0` is -1 before the first pixel.
        let (mut a0, mut color, mut k) = (-1i64, 0usize, 0usize);
        while a0 < w as i64 {
            // b1: the first change above and right of a0, to the other colour.
            while k > 0 && above[k - 1] as i64 > a0 {
                k -= 1;
            }
            while above[k] as i64 <= a0 && above[k] < w {
                k += 1;
            }
            let k1 = if k % 2 == color || above[k] >= w { k } else { k + 1 };
            let (b1, b2) = (above[k1.min(above.len() - 1)], above[(k1 + 1).min(above.len() - 1)]);
            if at > data.len() * 8 || here.len() > w + 1 {
                return None;
            }
            let v = peek(at);
            // (offset from b1, length): V0, VR1, VL1, H, P, VR2, VL2, VR3, VL3
            let vertical = |d: i64, n: usize| (Some(d), n);
            let (step, n) = if v >> 12 == 1 {
                vertical(0, 1)
            } else if v >> 10 == 0b011 {
                vertical(1, 3)
            } else if v >> 10 == 0b010 {
                vertical(-1, 3)
            } else if v >> 10 == 0b001 {
                at += 3;
                let mut x = a0.max(0) as usize;
                for side in [color, 1 - color] {
                    loop {
                        let (run, len) = tables[side][peek(at) as usize];
                        if len == 0 || at > data.len() * 8 {
                            return None;
                        }
                        at += len as usize;
                        x = (x + run as usize).min(w);
                        if run < 64 {
                            break;
                        }
                    }
                    here.push(x);
                }
                a0 = x as i64;
                continue;
            } else if v >> 9 == 0b0001 {
                at += 4;
                a0 = b2 as i64;
                continue;
            } else if v >> 7 == 0b000011 {
                vertical(2, 6)
            } else if v >> 7 == 0b000010 {
                vertical(-2, 6)
            } else if v >> 6 == 0b0000011 {
                vertical(3, 7)
            } else if v >> 6 == 0b0000010 {
                vertical(-3, 7)
            } else {
                return None;
            };
            at += n;
            let a1 = (b1 as i64 + step?).clamp(a0.max(0), w as i64);
            here.push(a1 as usize);
            a0 = a1;
            color = 1 - color;
        }
        let row = &mut out.pixels[y * w..][..w];
        for pair in here.chunks(2) {
            let (from, to) = (pair[0].min(w), pair.get(1).copied().unwrap_or(w).min(w));
            if from < to {
                row[from..to].fill(1);
            }
        }
        std::mem::swap(&mut above, &mut here);
        above.extend([w, w, w, w]);
    }
    // The end-of-block mark, if there is one, belongs to the data.
    for _ in 0..2 {
        if peek(at) >> 1 == 1 {
            at += 12;
        }
    }
    Some(at.div_ceil(8).min(data.len()))
}

// --- the decoding procedures -------------------------------------------------------

/// What a generic region is decoded with.
#[derive(Clone, Copy)]
struct Generic {
    template: u8,
    at: [(i8, i8); 4],
    tpgd: bool,
}

const NOMINAL: [[(i8, i8); 4]; 4] = [
    [(3, -1), (-3, -1), (2, -2), (-2, -2)],
    [(3, -1), (0, 0), (0, 0), (0, 0)],
    [(2, -1), (0, 0), (0, 0), (0, 0)],
    [(2, -1), (0, 0), (0, 0), (0, 0)],
];

/// The fixed pixels of the four templates, in the order of their bits from bit 0
/// on; `None` is the next adaptive pixel.
#[rustfmt::skip]
const SHAPES: [&[Option<(i8, i8)>]; 4] = [
    &[Some((-1,0)),Some((-2,0)),Some((-3,0)),Some((-4,0)),None,Some((2,-1)),Some((1,-1)),Some((0,-1)),Some((-1,-1)),Some((-2,-1)),
      None,None,Some((1,-2)),Some((0,-2)),Some((-1,-2)),None],
    &[Some((-1,0)),Some((-2,0)),Some((-3,0)),None,Some((2,-1)),Some((1,-1)),Some((0,-1)),Some((-1,-1)),Some((-2,-1)),Some((2,-2)),
      Some((1,-2)),Some((0,-2)),Some((-1,-2))],
    &[Some((-1,0)),Some((-2,0)),None,Some((1,-1)),Some((0,-1)),Some((-1,-1)),Some((-2,-1)),Some((1,-2)),Some((0,-2)),Some((-1,-2))],
    &[Some((-1,0)),Some((-2,0)),Some((-3,0)),Some((-4,0)),None,Some((1,-1)),Some((0,-1)),Some((-1,-1)),Some((-2,-1)),Some((-3,-1))],
];
/// The context of the bit that says a row is like the one above.
const SAME_ROW: [usize; 4] = [0x9b25, 0x0795, 0x00e5, 0x0195];

fn generic(q: &mut Mq, cx: &mut [Cx], g: &Generic, out: &mut Bitmap, skip: Option<&Bitmap>) {
    let (w, h) = (out.width, out.height);
    let t = g.template as usize & 3;
    // With the adaptive pixels where they usually are, each row above gives a
    // run of neighbouring bits, which is moved along.
    // (bits on this row, its shift, width and right end above, the same two above)
    let (n0, s1, w1, r1, s2, w2, r2) = [(4, 4, 7, 3, 11, 5, 2), (3, 3, 6, 3, 9, 4, 2), (2, 2, 5, 2, 7, 3, 1), (4, 4, 6, 2, 0, 0, 0)][t];
    let nominal = g.at[..if t == 0 { 4 } else { 1 }] == NOMINAL[t][..if t == 0 { 4 } else { 1 }];
    let mut at = g.at.iter();
    let shape: Vec<(i64, i64)> = SHAPES[t].iter().map(|p| p.unwrap_or_else(|| *at.next().unwrap_or(&(0, 0)))).map(|(x, y)| (x as i64, y as i64)).collect();
    let mut same = false;
    for y in 0..h {
        if g.tpgd {
            same ^= q.decode(&mut cx[SAME_ROW[t]]) == 1;
            if same {
                if y > 0 {
                    out.pixels.copy_within((y - 1) * w..y * w, y * w);
                }
                continue;
            }
        }
        let (before, rest) = out.pixels.split_at_mut(y * w);
        let row = &mut rest[..w];
        let up1: &[u8] = if y >= 1 { &before[(y - 1) * w..] } else { &[] };
        let up2: &[u8] = if y >= 2 && w2 > 0 { &before[(y - 2) * w..(y - 1) * w] } else { &[] };
        if nominal && skip.is_none() {
            let px = |r: &[u8], x: usize| r.get(x).copied().unwrap_or(0) as usize;
            let (mut a, mut b, mut c) = (0usize, 0usize, 0usize);
            for x in 0..r1 as usize {
                b = b << 1 | px(up1, x);
            }
            for x in 0..r2 as usize {
                c = c << 1 | px(up2, x);
            }
            let (m0, m1, m2) = ((1 << n0) - 1, (1 << w1) - 1, (1usize << w2) - 1);
            for x in 0..w {
                b = (b << 1 | px(up1, x + r1 as usize)) & m1;
                c = (c << 1 | px(up2, x + r2 as usize)) & m2;
                let v = q.decode(&mut cx[a | b << s1 | c << s2]);
                row[x] = v;
                a = (a << 1 | v as usize) & m0;
            }
        } else {
            for x in 0..w {
                if skip.is_some_and(|s| s.get(x as i64, y as i64) == 1) {
                    continue;
                }
                let mut v = 0usize;
                for (bit, &(dx, dy)) in shape.iter().enumerate() {
                    let (px, py) = (x as i64 + dx, y as i64 + dy);
                    let p = if px < 0 || px >= w as i64 || py < 0 || py > y as i64 {
                        0
                    } else if py == y as i64 {
                        rest[px as usize]
                    } else {
                        before[py as usize * w + px as usize]
                    };
                    v |= (p as usize) << bit;
                }
                rest[x] = q.decode(&mut cx[v]);
            }
        }
    }
}

struct Refine<'a> {
    template: u8,
    at: [(i8, i8); 2],
    typical: bool,
    reference: &'a Bitmap,
    dx: i64,
    dy: i64,
}

fn refine(q: &mut Mq, cx: &mut [Cx], r: &Refine, out: &mut Bitmap) {
    let mut same = false;
    // The reference's own middle pixel alone.
    let start = if r.template == 0 { 0x100 } else { 0x80 };
    for y in 0..out.height as i64 {
        if r.typical {
            same ^= q.decode(&mut cx[start]) == 1;
        }
        let ry = y - r.dy;
        for x in 0..out.width as i64 {
            let rx = x - r.dx;
            let p = |dx: i64, dy: i64| r.reference.get(rx + dx, ry + dy) as usize;
            if same {
                let m = p(0, 0);
                if (-1..=1).all(|j| (-1..=1).all(|i| p(i, j) == m)) {
                    out.pixels[y as usize * out.width + x as usize] = m as u8;
                    continue;
                }
            }
            let o = |dx: i64, dy: i64| out.get(x + dx, y + dy) as usize;
            let v = if r.template == 0 {
                o(-1, 0)
                    | o(1, -1) << 1
                    | o(0, -1) << 2
                    | o(r.at[0].0 as i64, r.at[0].1 as i64) << 3
                    | p(1, 1) << 4
                    | p(0, 1) << 5
                    | p(-1, 1) << 6
                    | p(1, 0) << 7
                    | p(0, 0) << 8
                    | p(-1, 0) << 9
                    | p(1, -1) << 10
                    | p(0, -1) << 11
                    | p(r.at[1].0 as i64, r.at[1].1 as i64) << 12
            } else {
                o(-1, 0)
                    | o(1, -1) << 1
                    | o(0, -1) << 2
                    | o(-1, -1) << 3
                    | p(1, 1) << 4
                    | p(0, 1) << 5
                    | p(1, 0) << 6
                    | p(0, 0) << 7
                    | p(-1, 0) << 8
                    | p(0, -1) << 9
            };
            out.pixels[y as usize * out.width + x as usize] = q.decode(&mut cx[v]);
        }
    }
}

/// How the instances of a text region are coded and placed.
struct Text {
    huffman: bool,
    refine: bool,
    log_strips: u32,
    corner: u8,
    transposed: bool,
    op: u8,
    offset: i64,
    instances: u64,
    rtemplate: u8,
    rat: [(i8, i8); 2],
    /// FS, DS, DT, RDW, RDH, RDX, RDY, RSIZE; with Huffman only.
    tables: Vec<Table>,
    /// Of the symbol numbers, with Huffman only.
    ids: Table,
    code_len: u32,
}

/// Where a text region's values come from.
enum Source<'s, 'a> {
    Arith(&'s mut Mq<'a>, &'s mut Ints),
    Huffman(&'s mut Bits<'a>),
}

struct Decoder {
    segments: HashMap<u32, Stored>,
    page: Bitmap,
    /// The page's height is not known before its end.
    open: bool,
    default: u8,
    work: u64,
    symbols: usize,
    drawn: bool,
}

enum Stored {
    Symbols { list: Rc<Vec<Rc<Bitmap>>>, contexts: Option<Rc<(Vec<Cx>, Vec<Cx>)>> },
    Patterns(Rc<Vec<Bitmap>>),
    Table(Rc<Table>),
    Region(Rc<Bitmap>),
}

struct Segment<'a> {
    number: u32,
    kind: u8,
    refers: Vec<u32>,
    data: &'a [u8],
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn pairs(d: &[u8], at: usize, out: &mut [(i8, i8)]) -> Option<()> {
    for (k, p) in out.iter_mut().enumerate() {
        let b = d.get(at + 2 * k..at + 2 * k + 2)?;
        *p = (b[0] as i8, b[1] as i8);
    }
    Some(())
}

/// A segment header at `d[at..]`: the segment without its data, the length of
/// its data (`None`: unknown) and where the header ends.
fn header(d: &[u8], mut at: usize) -> Option<(Segment<'_>, Option<usize>, usize)> {
    let number = be32(d, at)?;
    let flags = *d.get(at + 4)?;
    at += 5;
    let mut count = (*d.get(at)? >> 5) as usize;
    if count == 7 {
        count = (be32(d, at)? & 0x1fff_ffff) as usize;
        at += 4 + (count + 8) / 8;
    } else {
        at += 1;
    }
    if count > 1 << 16 {
        return None;
    }
    let size = if number <= 256 { 1 } else if number <= 65536 { 2 } else { 4 };
    let mut refers = Vec::with_capacity(count);
    for _ in 0..count {
        let v = d.get(at..at + size)?.iter().fold(0u32, |v, &b| v << 8 | b as u32);
        refers.push(v);
        at += size;
    }
    at += if flags & 0x40 != 0 { 4 } else { 1 };
    let length = be32(d, at)?;
    at += 4;
    let length = (length != u32::MAX).then_some(length as usize);
    Some((Segment { number, kind: flags & 63, refers, data: &[] }, length, at))
}

/// The segments of a stream: as PDF files have them (headers and data in turn),
/// or with the header of a file of its own, sequential or random-access.
fn segments(d: &[u8]) -> Vec<Segment<'_>> {
    let mut out: Vec<Segment> = Vec::new();
    let (mut at, mut random) = (0, false);
    if d.starts_with(b"\x97JB2\r\n\x1a\n") {
        let flags = d.get(8).copied().unwrap_or(1);
        random = flags & 1 == 0;
        at = if flags & 2 == 0 { 13 } else { 9 };
    }
    let mut lengths = Vec::new();
    while at < d.len() && out.len() < 1 << 16 {
        let Some((mut s, length, end)) = header(d, at) else { break };
        at = end;
        if random {
            lengths.push(length.unwrap_or(0));
            let last = s.kind == 51;
            out.push(s);
            if last {
                break;
            }
            continue;
        }
        let n = match length {
            Some(n) => n.min(d.len() - at),
            // Unknown: an immediate generic region, which ends with a mark and
            // the number of its rows.
            None => {
                let mmr = d.get(at + 17).is_some_and(|f| f & 1 == 1);
                let mark: &[u8] = if mmr { &[0, 0] } else { &[0xff, 0xac] };
                let from = at + 18;
                match d.get(from..).and_then(|r| r.windows(2).position(|w| w == mark)) {
                    Some(k) => (from + k + 6).min(d.len()) - at,
                    None => d.len() - at,
                }
            }
        };
        s.data = &d[at..at + n];
        at += n;
        out.push(s);
    }
    if random {
        for (s, n) in out.iter_mut().zip(lengths) {
            let end = at.saturating_add(n).min(d.len());
            s.data = &d[at.min(d.len())..end];
            at = end;
        }
    }
    out
}

/// Region segment information: width, height, place and how it is combined.
struct Area {
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    op: u8,
}

impl Decoder {
    fn pay(&mut self, pixels: u64) -> Option<()> {
        self.work = self.work.checked_sub(pixels)?;
        Some(())
    }

    fn bitmap(&mut self, width: usize, height: usize, fill: u8) -> Option<Bitmap> {
        self.pay((width as u64).saturating_mul(height as u64) + 64)?;
        Bitmap::new(width, height, fill)
    }

    fn area(&mut self, d: &[u8]) -> Option<Area> {
        Some(Area {
            width: be32(d, 0)? as usize,
            height: be32(d, 4)? as usize,
            x: be32(d, 8)? as i64,
            y: be32(d, 12)? as i64,
            op: d.get(16)? & 7,
        })
    }

    /// Puts a decoded region on the page, or keeps it for a later refinement.
    fn finish(&mut self, s: &Segment, area: &Area, b: Bitmap) {
        // Intermediate regions are only kept.
        if matches!(s.kind, 4 | 20 | 36 | 40) {
            self.segments.insert(s.number, Stored::Region(Rc::new(b)));
            return;
        }
        self.grow(area.y as usize + b.height);
        self.page.put(&b, area.x, area.y, area.op);
        self.drawn = true;
    }

    fn grow(&mut self, height: usize) {
        if self.open && height > self.page.height && self.page.width.checked_mul(height).is_some_and(|n| n <= LARGEST) {
            self.page.height = height;
            self.page.pixels.resize(self.page.width * height, self.default);
        }
    }

    fn referred(&self, s: &Segment) -> (Vec<Rc<Bitmap>>, Vec<Rc<Table>>) {
        let (mut symbols, mut tables) = (Vec::new(), Vec::new());
        for n in &s.refers {
            match self.segments.get(n) {
                Some(Stored::Symbols { list, .. }) if symbols.len() + list.len() <= SYMBOLS => symbols.extend(list.iter().cloned()),
                Some(Stored::Table(t)) => tables.push(t.clone()),
                _ => {}
            }
        }
        (symbols, tables)
    }

    fn segment(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        match s.kind {
            0 => self.dictionary(s),
            4 | 6 | 7 => self.text_region(s),
            16 => self.patterns(s),
            20 | 22 | 23 => self.halftone(s),
            36 | 38 | 39 => self.generic_region(s),
            40 | 42 | 43 => self.refinement_region(s),
            48 => {
                let (w, h) = (be32(d, 0)? as usize, be32(d, 4)?);
                let flags = *d.get(16)?;
                self.default = flags >> 2 & 1;
                self.open = h == u32::MAX;
                let h = if self.open { 0 } else { h as usize };
                self.page = self.bitmap(w, h, self.default)?;
                Some(())
            }
            50 => {
                self.grow((be32(d, 0)? as usize).saturating_add(1));
                Some(())
            }
            53 => {
                let t = Table::custom(d)?;
                self.segments.insert(s.number, Stored::Table(Rc::new(t)));
                Some(())
            }
            _ => Some(()),
        }
    }

    fn generic_region(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let mut area = self.area(d)?;
        let flags = *d.get(17)?;
        let mmr_coded = flags & 1 == 1;
        let mut g = Generic { template: flags >> 1 & 3, at: [(0, 0); 4], tpgd: flags & 8 != 0 };
        let mut at = 18;
        // The twelve-pixel template of the colour extension is not supported.
        if flags & 16 != 0 {
            return None;
        }
        if !mmr_coded {
            let n = if g.template == 0 { 4 } else { 1 };
            pairs(d, at, &mut g.at[..n])?;
            at += 2 * n;
        }
        let mut data = d.get(at..)?;
        // Unknown length: the rows are counted at the end.
        if data.len() >= 6 && (data[data.len() - 6..].starts_with(&[0xff, 0xac]) || mmr_coded && data[data.len() - 6..].starts_with(&[0, 0])) {
            let rows = be32(data, data.len() - 4)? as usize;
            if rows <= area.height && header_unknown(s) {
                area.height = rows;
                data = &data[..data.len() - 4];
            }
        }
        let mut b = self.bitmap(area.width, area.height, 0)?;
        if mmr_coded {
            mmr(data, &mut b)?;
        } else {
            let mut cx = vec![0; 1 << 16];
            generic(&mut Mq::new(data), &mut cx, &g, &mut b, None);
        }
        self.finish(s, &area, b);
        Some(())
    }

    fn refinement_region(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let area = self.area(d)?;
        let flags = *d.get(17)?;
        let template = flags & 1;
        let mut at = [(0, 0); 2];
        let mut from = 18;
        if template == 0 {
            pairs(d, from, &mut at)?;
            from += 4;
        }
        let stored = s.refers.iter().find_map(|n| match self.segments.get(n) {
            Some(Stored::Region(b)) => Some(b.clone()),
            _ => None,
        });
        // Without a region to start from, the page itself is refined.
        let reference = match stored {
            Some(b) => b,
            None => {
                let mut part = self.bitmap(area.width, area.height, 0)?;
                part.put(&self.page, -area.x, -area.y, 4);
                Rc::new(part)
            }
        };
        let mut b = self.bitmap(area.width, area.height, 0)?;
        let r = Refine { template, at, typical: flags & 2 != 0, reference: &reference, dx: 0, dy: 0 };
        let mut cx = vec![0; 1 << 13];
        refine(&mut Mq::new(d.get(from..)?), &mut cx, &r, &mut b);
        self.finish(s, &area, b);
        Some(())
    }

    fn patterns(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let flags = *d.first()?;
        let (w, h) = (*d.get(1)? as usize, *d.get(2)? as usize);
        let count = be32(d, 3)? as usize + 1;
        if w == 0 || h == 0 || count > 1 << 16 {
            return None;
        }
        let mut all = self.bitmap(w.checked_mul(count)?, h, 0)?;
        let data = d.get(7..)?;
        if flags & 1 == 1 {
            mmr(data, &mut all)?;
        } else {
            let template = flags >> 1 & 3;
            let mut at = NOMINAL[template as usize];
            at[0] = ((w as i64).min(128).wrapping_neg() as i8, 0);
            let g = Generic { template, at, tpgd: false };
            let mut cx = vec![0; 1 << 16];
            generic(&mut Mq::new(data), &mut cx, &g, &mut all, None);
        }
        let mut list = Vec::with_capacity(count);
        for k in 0..count {
            let mut p = self.bitmap(w, h, 0)?;
            p.put(&all, -((k * w) as i64), 0, 4);
            list.push(p);
        }
        self.segments.insert(s.number, Stored::Patterns(Rc::new(list)));
        Some(())
    }

    fn halftone(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let area = self.area(d)?;
        let flags = *d.get(17)?;
        let (mmr_coded, template, skips, op, default) = (flags & 1 == 1, flags >> 1 & 3, flags & 8 != 0, flags >> 4 & 7, flags >> 7);
        let (gw, gh) = (be32(d, 18)? as usize, be32(d, 22)? as usize);
        let (gx, gy) = (be32(d, 26)? as i32 as i64, be32(d, 30)? as i32 as i64);
        let (rx, ry) = (be16(d, 34)? as i64, be16(d, 36)? as i64);
        let patterns = s.refers.iter().find_map(|n| match self.segments.get(n) {
            Some(Stored::Patterns(p)) => Some(p.clone()),
            _ => None,
        })?;
        let (pw, ph) = (patterns.first()?.width, patterns.first()?.height);
        let bits = usize::BITS - (patterns.len() - 1).leading_zeros();
        let bits = bits.max(1);
        let cells = gw.checked_mul(gh).filter(|&n| n <= LARGEST / 4)?;
        self.pay(cells as u64 * (bits as u64 + (pw * ph) as u64))?;
        let place = |m: usize, n: usize| {
            let (m, n) = (m as i64, n as i64);
            ((gx + m * ry + n * rx) >> 8, (gy + m * rx - n * ry) >> 8)
        };
        let mut b = self.bitmap(area.width, area.height, default)?;
        let skip = if skips {
            let mut k = self.bitmap(gw, gh, 0)?;
            for m in 0..gh {
                for n in 0..gw {
                    let (x, y) = place(m, n);
                    k.pixels[m * gw + n] = (x + pw as i64 <= 0 || x >= b.width as i64 || y + ph as i64 <= 0 || y >= b.height as i64) as u8;
                }
            }
            Some(k)
        } else {
            None
        };
        let mut data = d.get(38..)?;
        let mut at = NOMINAL[template as usize];
        if template > 1 {
            at[0] = (2, -1);
        }
        let g = Generic { template, at, tpgd: false };
        let mut q = Mq::new(data);
        let mut cx = vec![0; 1 << 16];
        let mut value = vec![0u32; cells];
        let mut above = self.bitmap(gw, gh, 0)?;
        for bit in (0..bits).rev() {
            let mut plane = self.bitmap(gw, gh, 0)?;
            if mmr_coded {
                let used = mmr(data, &mut plane)?;
                data = &data[used..];
            } else {
                generic(&mut q, &mut cx, &g, &mut plane, skip.as_ref());
            }
            // Grey code: each plane is told apart from the one above.
            for ((p, a), v) in plane.pixels.iter_mut().zip(&above.pixels).zip(&mut value) {
                *p ^= a;
                *v |= (*p as u32) << bit;
            }
            above = plane;
        }
        for m in 0..gh {
            for n in 0..gw {
                let (x, y) = place(m, n);
                let p = &patterns[(value[m * gw + n] as usize).min(patterns.len() - 1)];
                b.put(p, x, y, op);
            }
        }
        self.finish(s, &area, b);
        Some(())
    }

    /// The instances of a text region (6.4), onto `out`.
    fn instances(
        &mut self,
        t: &Text,
        symbols: &[Rc<Bitmap>],
        from: &mut Source,
        refine_cx: &mut [Cx],
        out: &mut Bitmap,
    ) -> Option<()> {
        const FS: usize = 0;
        const DS: usize = 1;
        const DT: usize = 2;
        const RDW: usize = 3;
        const RSIZE: usize = 7;
        let strips = 1i64 << t.log_strips;
        let value = |from: &mut Source, table: usize, pick: fn(&mut Ints) -> &mut [Cx; 512]| match from {
            Source::Arith(q, i) => q.int(pick(i)),
            Source::Huffman(b) => t.tables[table].value(b),
        };
        let dt: fn(&mut Ints) -> &mut [Cx; 512] = |i| &mut i.dt;
        let mut strip_t = -value(from, DT, dt)?.checked_mul(strips)?;
        let (mut first_s, mut done, mut rounds) = (0i64, 0u64, 0u64);
        while done < t.instances {
            strip_t = strip_t.checked_add(value(from, DT, dt)?.checked_mul(strips)?)?;
            first_s = first_s.checked_add(value(from, FS, |i| &mut i.fs)?)?;
            let mut s = first_s;
            loop {
                rounds += 1;
                if rounds > 2 * t.instances + 16 || done > t.instances {
                    return None;
                }
                let inside = if strips == 1 {
                    0
                } else {
                    match from {
                        Source::Arith(q, i) => q.int(&mut i.it)?,
                        Source::Huffman(b) => b.take(t.log_strips)? as i64,
                    }
                };
                let at_t = strip_t.checked_add(inside)?;
                let id = match from {
                    Source::Arith(q, i) => q.id(&mut i.id, t.code_len),
                    Source::Huffman(b) => t.ids.value(b)? as usize,
                };
                let symbol = symbols.get(id)?.clone();
                let refined = t.refine
                    && match from {
                        Source::Arith(q, i) => q.int(&mut i.ri)? != 0,
                        Source::Huffman(b) => b.bit()? != 0,
                    };
                let symbol = if !refined {
                    symbol
                } else {
                    let dw = value(from, RDW, |i| &mut i.rdw)?;
                    let dh = value(from, RDW + 1, |i| &mut i.rdh)?;
                    let dx = value(from, RDW + 2, |i| &mut i.rdx)?;
                    let dy = value(from, RDW + 3, |i| &mut i.rdy)?;
                    let w = usize::try_from((symbol.width as i64).checked_add(dw)?).ok()?;
                    let h = usize::try_from((symbol.height as i64).checked_add(dh)?).ok()?;
                    let mut b = self.bitmap(w, h, 0)?;
                    let r = Refine {
                        template: t.rtemplate,
                        at: t.rat,
                        typical: false,
                        reference: &symbol,
                        dx: (dw >> 1).checked_add(dx)?,
                        dy: (dh >> 1).checked_add(dy)?,
                    };
                    match from {
                        Source::Arith(q, _) => refine(q, refine_cx, &r, &mut b),
                        Source::Huffman(bits) => {
                            let n = usize::try_from(t.tables[RSIZE].value(bits)?).ok()?;
                            bits.align();
                            refine(&mut Mq::new(bits.rest()), refine_cx, &r, &mut b);
                            bits.skip(n);
                        }
                    }
                    Rc::new(b)
                };
                let (w, h) = (symbol.width as i64, symbol.height as i64);
                let (right, bottom) = (t.corner >= 2, t.corner == 0 || t.corner == 2);
                if !t.transposed && right {
                    s = s.checked_add(w - 1)?;
                }
                if t.transposed && bottom {
                    s = s.checked_add(h - 1)?;
                }
                let (x, y) = if t.transposed { (at_t, s) } else { (s, at_t) };
                let x = if right { x.checked_sub(w - 1)? } else { x };
                let y = if bottom { y.checked_sub(h - 1)? } else { y };
                self.pay((w * h) as u64 + 32)?;
                out.put(&symbol, x, y, t.op);
                if !t.transposed && !right {
                    s = s.checked_add(w - 1)?;
                }
                if t.transposed && !bottom {
                    s = s.checked_add(h - 1)?;
                }
                done += 1;
                match value(from, DS, |i| &mut i.ds) {
                    Some(d) => s = s.checked_add(d)?.checked_add(t.offset)?,
                    None => break,
                }
            }
        }
        Some(())
    }

    fn text_region(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let area = self.area(d)?;
        let flags = be16(d, 17)?;
        let mut at = 19;
        let (symbols, mut own) = self.referred(s);
        own.reverse();
        let mut t = Text {
            huffman: flags & 1 != 0,
            refine: flags & 2 != 0,
            log_strips: (flags >> 2 & 3) as u32,
            corner: (flags >> 4 & 3) as u8,
            transposed: flags & 64 != 0,
            op: (flags >> 7 & 3) as u8,
            offset: ((flags >> 10 & 31) as i64) - if flags & 0x4000 != 0 { 32 } else { 0 },
            instances: 0,
            rtemplate: (flags >> 15) as u8,
            rat: [(0, 0); 2],
            tables: Vec::new(),
            ids: Table::default(),
            code_len: usize::BITS - symbols.len().max(1).saturating_sub(1).leading_zeros(),
        };
        if t.huffman {
            let h = be16(d, at)?;
            at += 2;
            // Which table each value takes; 3 (or the last) is the file's own.
            #[rustfmt::skip]
            let choices: [(u16, &[usize]); 8] = [
                (h & 3, &[6, 7, 0]), (h >> 2 & 3, &[8, 9, 10]), (h >> 4 & 3, &[11, 12, 13]),
                (h >> 6 & 3, &[14, 15, 0]), (h >> 8 & 3, &[14, 15, 0]), (h >> 10 & 3, &[14, 15, 0]), (h >> 12 & 3, &[14, 15, 0]),
                (h >> 14 & 1, &[1]),
            ];
            for (pick, standard) in choices {
                let n = standard.get(pick as usize).copied().unwrap_or(0);
                t.tables.push(if n > 0 { Table::standard(n) } else { (*own.pop()?).clone() });
            }
        }
        if t.refine && t.rtemplate == 0 {
            pairs(d, at, &mut t.rat)?;
            at += 4;
        }
        t.instances = be32(d, at)? as u64;
        at += 4;
        if t.instances > 1 << 22 {
            return None;
        }
        let mut b = self.bitmap(area.width, area.height, (flags >> 9 & 1) as u8)?;
        let mut cx = vec![0; 1 << 13];
        let data = d.get(at..)?;
        if t.huffman {
            let mut bits = Bits { data, at: 0 };
            t.ids = symbol_table(&mut bits, symbols.len())?;
            self.instances(&t, &symbols, &mut Source::Huffman(&mut bits), &mut cx, &mut b)?;
        } else {
            let mut q = Mq::new(data);
            let mut ints = Ints::new(t.code_len);
            self.instances(&t, &symbols, &mut Source::Arith(&mut q, &mut ints), &mut cx, &mut b)?;
        }
        self.finish(s, &area, b);
        Some(())
    }

    fn dictionary(&mut self, s: &Segment) -> Option<()> {
        let d = s.data;
        let flags = be16(d, 0)?;
        let huffman = flags & 1 != 0;
        let aggregate = flags & 2 != 0;
        let template = (flags >> 10 & 3) as u8;
        let rtemplate = (flags >> 12 & 1) as u8;
        let mut at = 2;
        let mut g = Generic { template, at: [(0, 0); 4], tpgd: false };
        if !huffman {
            let n = if template == 0 { 4 } else { 1 };
            pairs(d, at, &mut g.at[..n])?;
            at += 2 * n;
        }
        let mut rat = [(0, 0); 2];
        if aggregate && rtemplate == 0 {
            pairs(d, at, &mut rat)?;
            at += 4;
        }
        let exported = be32(d, at)? as usize;
        let new = be32(d, at + 4)? as usize;
        at += 8;
        let (input, mut own) = self.referred(s);
        own.reverse();
        if new > SYMBOLS || input.len() + new > SYMBOLS {
            return None;
        }
        // Height, width, size of the bitmap, number of instances.
        let mut tables = Vec::new();
        if huffman {
            #[rustfmt::skip]
            let choices: [(u16, &[usize]); 4] =
                [(flags >> 2 & 3, &[4, 5]), (flags >> 4 & 3, &[2, 3]), (flags >> 6 & 1, &[1]), (flags >> 7 & 1, &[1])];
            for (k, (pick, standard)) in choices.into_iter().enumerate() {
                // The last one is only there to place several instances.
                if k == 3 && !aggregate {
                    break;
                }
                let n = standard.get(pick as usize).copied().unwrap_or(0);
                tables.push(if n > 0 { Table::standard(n) } else { (*own.pop()?).clone() });
            }
        }
        // Contexts may go on from an earlier dictionary.
        let kept = (flags & 0x100 != 0)
            .then(|| {
                s.refers.iter().rev().find_map(|n| match self.segments.get(n) {
                    Some(Stored::Symbols { contexts, .. }) => contexts.clone(),
                    _ => None,
                })
            })
            .flatten();
        let (mut gb, mut gr) = kept.map_or_else(|| (vec![0; 1 << 16], vec![0; 1 << 13]), |c| (c.0.clone(), c.1.clone()));

        let data = d.get(at..)?;
        let mut bits = Bits { data, at: 0 };
        let mut q = Mq::new(if huffman { b"" } else { data });
        let total = input.len() + new;
        let mut code_len = usize::BITS - total.max(1).saturating_sub(1).leading_zeros();
        if huffman {
            code_len = code_len.max(1);
        }
        let mut ints = Ints::new(code_len);
        let (mut iadh, mut iadw, mut iaex, mut iaai) = ([0; 512], [0; 512], [0; 512], [0; 512]);
        // All symbols that are known so far: the referred ones, then the new.
        let mut all = input.clone();
        let mut height = 0i64;
        let mut classes = 0;
        while all.len() < total {
            classes += 1;
            if classes > 2 * new + 16 {
                return None;
            }
            let dh = if huffman { tables[0].value(&mut bits)? } else { q.int(&mut iadh)? };
            height = height.checked_add(dh)?;
            let h = usize::try_from(height).ok().filter(|&h| h < 1 << 16)?;
            let mut width = 0i64;
            let mut widths = Vec::new();
            loop {
                let dw = if huffman { tables[1].read(&mut bits)? } else { q.int(&mut iadw) };
                let Some(dw) = dw else { break };
                width = width.checked_add(dw)?;
                let w = usize::try_from(width).ok().filter(|&w| w < 1 << 16)?;
                if all.len() + widths.len() >= total {
                    return None;
                }
                if huffman && !aggregate {
                    widths.push(w);
                    self.pay(64)?;
                    continue;
                }
                let mut b = self.bitmap(w, h, 0)?;
                if !aggregate {
                    generic(&mut q, &mut gb, &g, &mut b, None);
                } else {
                    let count = if huffman { tables[3].value(&mut bits)? } else { q.int(&mut iaai)? };
                    if count > 1 {
                        // Put together from known symbols like a text region.
                        let mut t = Text {
                            huffman,
                            refine: true,
                            log_strips: 0,
                            corner: 1,
                            transposed: false,
                            op: 0,
                            offset: 0,
                            instances: (count as u64).min(1 << 16),
                            rtemplate,
                            rat,
                            tables: Vec::new(),
                            ids: Table::default(),
                            code_len,
                        };
                        if huffman {
                            t.tables = [6, 8, 11, 15, 15, 15, 15, 1].map(Table::standard).to_vec();
                            t.ids = Table::new((0..all.len()).map(|k| (code_len as u8, 0, k as i64, Line::Up)))?;
                            self.instances(&t, &all, &mut Source::Huffman(&mut bits), &mut gr, &mut b)?;
                        } else {
                            self.instances(&t, &all, &mut Source::Arith(&mut q, &mut ints), &mut gr, &mut b)?;
                        }
                    } else {
                        // One known symbol, refined.
                        let (id, dx, dy, size) = if huffman {
                            let id = bits.take(code_len)? as usize;
                            let exact = Table::standard(15);
                            let (dx, dy) = (exact.value(&mut bits)?, exact.value(&mut bits)?);
                            let size = Table::standard(1).value(&mut bits)?;
                            bits.align();
                            (id, dx, dy, size)
                        } else {
                            (q.id(&mut ints.id, code_len), q.int(&mut ints.rdx)?, q.int(&mut ints.rdy)?, 0)
                        };
                        let reference = all.get(id)?.clone();
                        let r = Refine { template: rtemplate, at: rat, typical: false, reference: &reference, dx, dy };
                        if huffman {
                            refine(&mut Mq::new(bits.rest()), &mut gr, &r, &mut b);
                            bits.skip(usize::try_from(size).ok()?);
                        } else {
                            refine(&mut q, &mut gr, &r, &mut b);
                        }
                    }
                }
                all.push(Rc::new(b));
            }
            if huffman && !aggregate {
                // One bitmap holds all symbols of this height side by side.
                let size = usize::try_from(tables[2].value(&mut bits)?).ok()?;
                bits.align();
                let sum: usize = widths.iter().sum();
                let mut strip = self.bitmap(sum, h, 0)?;
                if size == 0 {
                    let row = sum.div_ceil(8);
                    let raw = bits.rest().get(..row.checked_mul(h)?)?;
                    for y in 0..h {
                        for x in 0..sum {
                            strip.pixels[y * sum + x] = raw[y * row + x / 8] >> (7 - x % 8) & 1;
                        }
                    }
                    bits.skip(row * h);
                } else {
                    mmr(bits.rest().get(..size)?, &mut strip)?;
                    bits.skip(size);
                }
                let mut x = 0;
                for w in widths {
                    let mut b = self.bitmap(w, h, 0)?;
                    b.put(&strip, -(x as i64), 0, 4);
                    x += w;
                    all.push(Rc::new(b));
                }
            }
        }
        // Which of them this dictionary passes on: runs of "no" and "yes".
        let mut list = Vec::new();
        let (mut k, mut yes, mut turns) = (0usize, false, 0usize);
        let export = Table::standard(1);
        while k < all.len() {
            turns += 1;
            if turns > 2 * all.len() + 16 {
                return None;
            }
            let run = if huffman { export.value(&mut bits)? } else { q.int(&mut iaex)? };
            let run = usize::try_from(run).ok().filter(|&r| r <= all.len() - k)?;
            if yes {
                list.extend_from_slice(&all[k..k + run]);
            }
            k += run;
            yes = !yes;
        }
        if list.len() != exported {
            return None;
        }
        self.symbols = self.symbols.checked_add(list.len()).filter(|&n| n <= 4 * SYMBOLS)?;
        let contexts = (flags & 0x200 != 0).then(|| Rc::new((gb, gr)));
        self.segments.insert(s.number, Stored::Symbols { list: Rc::new(list), contexts });
        Some(())
    }
}

/// Was the length of this generic region left open?
fn header_unknown(s: &Segment) -> bool {
    matches!(s.kind, 38 | 39)
}

/// The codes of the symbol numbers of a Huffman text region (7.4.3.1.7).
fn symbol_table(b: &mut Bits, count: usize) -> Option<Table> {
    let lengths: Vec<u8> = (0..35).map(|_| b.take(4).map(|v| v as u8)).collect::<Option<_>>()?;
    let runs = Table::new(lengths.iter().enumerate().map(|(k, &len)| (len, 0, k as i64, Line::Up)))?;
    let mut all: Vec<u8> = Vec::with_capacity(count);
    while all.len() < count {
        let (len, n) = match runs.value(b)? {
            v @ 0..=31 => (v as u8, 1),
            32 => (*all.last()?, b.take(2)? + 3),
            33 => (0, b.take(3)? + 3),
            _ => (0, b.take(7)? + 11),
        };
        for _ in 0..n {
            all.push(len);
        }
    }
    b.align();
    all.truncate(count);
    Table::new(all.into_iter().enumerate().map(|(k, len)| (len, 0, k as i64, Line::Up)))
}

/// The first page of a JBIG2 stream, `width` by `height` pixels as the PDF file
/// says; `globals` is the stream that several pages share. `None` if nothing of
/// it can be decoded.
pub fn decode(globals: &[u8], data: &[u8], width: usize, height: usize) -> Option<Bitmap> {
    let mut d = Decoder {
        segments: HashMap::new(),
        page: Bitmap::new(width, height, 0)?,
        open: false,
        default: 0,
        work: WORK,
        symbols: 0,
        drawn: false,
    };
    for s in segments(globals).iter().chain(&segments(data)) {
        if s.kind == 49 || s.kind == 51 {
            if s.kind == 49 && d.drawn {
                break;
            }
            continue;
        }
        // A segment that cannot be decoded costs what it held, not the page.
        let _ = d.segment(s);
        if d.work == 0 {
            break;
        }
    }
    if !d.drawn {
        return None;
    }
    if d.page.width != width || d.page.height != height {
        let mut out = Bitmap::new(width, height, d.default)?;
        out.put(&d.page, 0, 0, 4);
        return Some(out);
    }
    Some(d.page)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files and the picture they all hold: see `tests/jbig2/SOURCE`.
    fn cases() -> Vec<(String, Vec<u8>)> {
        let dir = std::env::var_os("JBIG2_TESTS").map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/src/jbig2_tests").into(), std::path::PathBuf::from);
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            // Annex H of the standard is a picture of its own.
            .filter(|e| e.path().extension().is_some_and(|x| x == "jbig2") && e.file_name() != "annex-h.jbig2")
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
            .collect();
        all.sort();
        all
    }

    /// The reference picture: a 1-bit BMP, bottom row first.
    fn reference() -> Bitmap {
        let b: &[u8] = include_bytes!("jbig2_tests/bitmap.bmp");
        let int = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let (start, w, h) = (int(10), int(18), int(22));
        // Which of the two colours is the darker one.
        let black = usize::from(b[54] as usize + b[55] as usize + b[56] as usize > b[58] as usize + b[59] as usize + b[60] as usize);
        let row = w.div_ceil(32) * 4;
        let mut out = Bitmap::new(w, h, 0).unwrap();
        for y in 0..h {
            for x in 0..w {
                let v = (b[start + (h - 1 - y) * row + x / 8] >> (7 - x % 8) & 1) as usize;
                out.pixels[y * w + x] = u8::from(v == black);
            }
        }
        out
    }

    #[test]
    fn every_way_of_coding_gives_the_same_picture() {
        let want = reference();
        let mut wrong = Vec::new();
        assert!(!cases().is_empty());
        eprintln!("{} files", cases().len());
        for (name, data) in cases() {
            let got = decode(b"", &data, want.width, want.height);
            let off = got.map_or(usize::MAX, |g| g.pixels.iter().zip(&want.pixels).filter(|(a, b)| a != b).count());
            if off != 0 {
                wrong.push(format!("{name}: {off}"));
            }
        }
        assert!(wrong.is_empty(), "{} differ: {wrong:#?}", wrong.len());
    }

    #[test]
    fn damaged_streams_end() {
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize
        };
        for (_, data) in cases().into_iter().filter(|c| c.1.len() < 4000) {
            for _ in 0..12 {
                let mut d = data.clone();
                for _ in 0..1 + noise() % 4 {
                    let at = 13 + noise() % (d.len() - 13);
                    d[at] = noise() as u8;
                }
                d.truncate(13 + noise() % d.len());
                let _ = decode(b"", &d, 399, 400);
            }
        }
        for _ in 0..2000 {
            let d: Vec<u8> = (0..noise() % 200).map(|_| noise() as u8).collect();
            let _ = decode(&d, &d, 64, 64);
        }
    }
}
